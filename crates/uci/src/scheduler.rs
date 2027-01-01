//! Shares one engine between live analysis and queries.
//!
//! A single worker task owns the engine, so there is never more than one search
//! at a time and never a new position before the old search has ended.

use std::{
    collections::VecDeque,
    pin::pin,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use chess_core::GamePosition;
use thiserror::Error;
use tokio::{
    sync::{mpsc, oneshot, watch},
    time::{Instant, sleep_until},
};

use crate::{
    analysis::{Analysis, Collector},
    engine::{Engine, EngineConfig, EngineError, EngineInfo, SearchLimit},
    protocol::Message,
};

/// Live results are published at most this often.
const PUBLISH_INTERVAL: Duration = Duration::from_millis(100);
/// Extra time a query may take before it is stopped from outside.
const QUERY_GRACE: Duration = Duration::from_secs(2);
/// How long an engine may take to react to `stop`.
const STOP_TIMEOUT: Duration = Duration::from_secs(5);
/// This many failures within the window and the engine is given up on.
const MAX_FAILURES: usize = 3;
const FAILURE_WINDOW: Duration = Duration::from_secs(60);
const FIRST_RETRY_DELAY: Duration = Duration::from_millis(250);
const CACHE_SIZE: usize = 256;

/// A bounded search that takes priority over live analysis.
#[derive(Debug, Clone)]
pub struct Query {
    pub position: GamePosition,
    /// Number of alternative moves to report.
    pub lines: u32,
    pub time: Duration,
    /// Optionally stop earlier, at this depth.
    pub depth: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum AnalyzerError {
    #[error("the game is over in this position, there is nothing to analyse")]
    GameOver,
    #[error("the engine returned no usable result")]
    NoResult,
    #[error(transparent)]
    Engine(#[from] EngineError),
    #[error("the analyzer has been shut down")]
    Closed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EngineStatus {
    Ready,
    /// The engine failed and will be started again shortly.
    Restarting(EngineError),
    /// The engine failed repeatedly. Only [`Analyzer::restart`] helps.
    Failed(EngineError),
}

/// The latest live result.
#[derive(Debug, Clone, Default)]
pub struct LiveUpdate {
    /// Matches the value returned by [`Analyzer::set_live`].
    pub id: u64,
    /// `None` until the first result for the position is in.
    pub analysis: Option<Arc<Analysis>>,
}

/// Handle to the engine worker. Cheap to clone; the engine stops when the last
/// clone is dropped.
#[derive(Debug, Clone)]
pub struct Analyzer {
    commands: mpsc::UnboundedSender<Command>,
    live: watch::Receiver<LiveUpdate>,
    status: watch::Receiver<EngineStatus>,
    next_live_id: Arc<AtomicU64>,
    info: EngineInfo,
}

impl Analyzer {
    /// Starts the engine and waits until it is ready.
    pub async fn start(config: EngineConfig) -> Result<Self, EngineError> {
        let engine = Engine::start(&config).await?;
        let info = engine.info().clone();
        let (commands, commands_rx) = mpsc::unbounded_channel();
        let (live_tx, live) = watch::channel(LiveUpdate::default());
        let (status_tx, status) = watch::channel(EngineStatus::Ready);
        let worker = Worker {
            config,
            commands: commands_rx,
            engine: Some(engine),
            live: None,
            live_tx,
            status_tx,
            queries: VecDeque::new(),
            cache: Cache::default(),
            failures: VecDeque::new(),
            retry_at: None,
            restart: false,
            closing: false,
            shutdown_reply: None,
        };
        tokio::spawn(worker.run());
        Ok(Self {
            commands,
            live,
            status,
            next_live_id: Arc::new(AtomicU64::new(1)),
            info,
        })
    }

    pub fn engine_info(&self) -> &EngineInfo {
        &self.info
    }

    /// Analyses a position until it is replaced. Returns the ID that updates for
    /// this position will carry.
    pub fn set_live(&self, position: GamePosition, lines: u32) -> u64 {
        self.send_live(Some((position, lines)))
    }

    pub fn stop_live(&self) {
        self.send_live(None);
    }

    /// Live results, already limited to about ten updates per second.
    pub fn live_updates(&self) -> watch::Receiver<LiveUpdate> {
        self.live.clone()
    }

    pub fn status(&self) -> watch::Receiver<EngineStatus> {
        self.status.clone()
    }

    /// Runs a bounded search. Live analysis pauses meanwhile and then resumes.
    /// Dropping the returned future cancels the search.
    pub async fn query(&self, query: Query) -> Result<Arc<Analysis>, AnalyzerError> {
        if query.position.game_over().is_some() {
            return Err(AnalyzerError::GameOver);
        }
        let (reply, result) = oneshot::channel();
        self.commands
            .send(Command::Query(PendingQuery {
                query: Box::new(query),
                reply,
            }))
            .map_err(|_| AnalyzerError::Closed)?;
        result.await.unwrap_or(Err(AnalyzerError::Closed))
    }

    /// Starts the engine again, for example after [`EngineStatus::Failed`].
    pub fn restart(&self) {
        let _ = self.commands.send(Command::Restart);
    }

    /// Ends the engine process and waits until it is gone.
    pub async fn shutdown(self) {
        let (reply, done) = oneshot::channel();
        if self.commands.send(Command::Shutdown(reply)).is_ok() {
            let _ = done.await;
        }
    }

    fn send_live(&self, target: Option<(GamePosition, u32)>) -> u64 {
        let id = self.next_live_id.fetch_add(1, Ordering::Relaxed);
        let _ = self.commands.send(Command::SetLive { id, target });
        id
    }
}

#[derive(Debug)]
enum Command {
    SetLive {
        id: u64,
        target: Option<(GamePosition, u32)>,
    },
    Query(PendingQuery),
    Restart,
    Shutdown(oneshot::Sender<()>),
}

type QueryResult = Result<Arc<Analysis>, AnalyzerError>;

#[derive(Debug)]
struct PendingQuery {
    query: Box<Query>,
    reply: oneshot::Sender<QueryResult>,
}

struct Live {
    id: u64,
    position: GamePosition,
    lines: u32,
    best: Option<Arc<Analysis>>,
    /// The engine ended the search by itself; there is nothing left to find.
    finished: bool,
}

enum Task {
    Live(u64),
    Query(PendingQuery),
}

enum Event {
    Engine(Option<Message>),
    Command(Option<Command>),
    Cancelled,
    Deadline,
    Publish,
}

struct Worker {
    config: EngineConfig,
    commands: mpsc::UnboundedReceiver<Command>,
    /// `None` while waiting for a restart, or after giving up.
    engine: Option<Engine>,
    live: Option<Live>,
    live_tx: watch::Sender<LiveUpdate>,
    status_tx: watch::Sender<EngineStatus>,
    queries: VecDeque<PendingQuery>,
    cache: Cache,
    failures: VecDeque<Instant>,
    retry_at: Option<Instant>,
    restart: bool,
    closing: bool,
    shutdown_reply: Option<oneshot::Sender<()>>,
}

impl Worker {
    async fn run(mut self) {
        loop {
            self.accept_waiting_commands();
            if self.closing {
                break;
            }
            if self.restart {
                self.restart = false;
                self.failures.clear();
                self.retry_at = None;
                if let Some(engine) = self.engine.take() {
                    engine.quit().await;
                }
                self.start_engine().await;
                continue;
            }
            if self.engine.is_none() {
                self.wait_without_engine().await;
                continue;
            }
            if let Some(pending) = self.queries.pop_front() {
                self.run_query(pending).await;
            } else if let Some(id) = self.runnable_live() {
                self.search(Task::Live(id)).await;
            } else {
                self.wait_idle().await;
            }
        }
        if let Some(engine) = self.engine.take() {
            engine.quit().await;
        }
        if let Some(reply) = self.shutdown_reply.take() {
            let _ = reply.send(());
        }
    }

    fn accept_waiting_commands(&mut self) {
        loop {
            match self.commands.try_recv() {
                Ok(command) => self.accept(Some(command)),
                Err(mpsc::error::TryRecvError::Empty) => return,
                Err(mpsc::error::TryRecvError::Disconnected) => return self.accept(None),
            }
        }
    }

    /// Records what was asked. `None` means all handles are gone.
    fn accept(&mut self, command: Option<Command>) {
        match command {
            Some(Command::SetLive { id, target }) => {
                self.live = target.map(|(position, lines)| Live {
                    id,
                    finished: position.game_over().is_some(),
                    position,
                    lines,
                    best: None,
                });
                self.live_tx.send_replace(LiveUpdate { id, analysis: None });
            }
            Some(Command::Query(pending)) => self.queries.push_back(pending),
            Some(Command::Restart) => self.restart = true,
            Some(Command::Shutdown(reply)) => {
                self.shutdown_reply = Some(reply);
                self.closing = true;
            }
            None => self.closing = true,
        }
    }

    fn runnable_live(&self) -> Option<u64> {
        self.live.as_ref().filter(|l| !l.finished).map(|l| l.id)
    }

    async fn wait_idle(&mut self) {
        let Some(engine) = self.engine.as_mut() else {
            return;
        };
        let event = tokio::select! {
            command = self.commands.recv() => Event::Command(command),
            message = engine.next_message() => Event::Engine(message),
        };
        match event {
            Event::Command(command) => self.accept(command),
            Event::Engine(None) => {
                let error = engine.exit_error().await;
                self.engine_failed(error);
            }
            _ => {}
        }
    }

    async fn wait_without_engine(&mut self) {
        let Some(retry_at) = self.retry_at else {
            // Given up. Queries must not wait for something that will not happen.
            if let EngineStatus::Failed(error) = &*self.status_tx.borrow() {
                for pending in self.queries.drain(..) {
                    let _ = pending.reply.send(Err(error.clone().into()));
                }
            }
            let command = self.commands.recv().await;
            return self.accept(command);
        };
        tokio::select! {
            command = self.commands.recv() => self.accept(command),
            () = sleep_until(retry_at) => {
                self.retry_at = None;
                self.start_engine().await;
            }
        }
    }

    async fn start_engine(&mut self) {
        let config = self.config.clone();
        let mut start = pin!(Engine::start(&config));
        // A start can take long. Shutting down must not wait for it.
        let result = loop {
            tokio::select! {
                result = &mut start => break result,
                command = self.commands.recv() => self.accept(command),
            }
            if self.closing {
                return;
            }
        };
        match result {
            Ok(engine) => {
                self.engine = Some(engine);
                self.status_tx.send_replace(EngineStatus::Ready);
            }
            Err(error) => self.engine_failed(error),
        }
    }

    /// Drops the engine, which also kills it if it still runs, and plans what
    /// happens next.
    fn engine_failed(&mut self, error: EngineError) {
        self.engine = None;
        let now = Instant::now();
        self.failures.push_back(now);
        self.failures
            .retain(|t| now.duration_since(*t) < FAILURE_WINDOW);
        let count = self.failures.len();
        let status = if count >= MAX_FAILURES {
            self.retry_at = None;
            EngineStatus::Failed(error)
        } else {
            self.retry_at = Some(now + FIRST_RETRY_DELAY * 4u32.pow(count as u32 - 1));
            EngineStatus::Restarting(error)
        };
        self.status_tx.send_replace(status);
    }

    async fn run_query(&mut self, pending: PendingQuery) {
        if pending.reply.is_closed() {
            return;
        }
        if let Some(hit) = self.cache.get(&pending.query) {
            let _ = pending.reply.send(Ok(hit));
            return;
        }
        self.search(Task::Query(pending)).await;
    }

    /// Runs one search to its end, including the engine's final `bestmove`.
    async fn search(&mut self, mut task: Task) {
        let Some(engine) = self.engine.as_mut() else {
            return;
        };
        let (position, wanted_lines, limit) = match &task {
            Task::Query(p) => {
                let limit = SearchLimit {
                    time: p.query.time,
                    depth: p.query.depth,
                };
                (p.query.position.clone(), p.query.lines, Some(limit))
            }
            Task::Live(_) => match &self.live {
                Some(live) => (live.position.clone(), live.lines, None),
                None => return,
            },
        };
        let legal = u32::try_from(position.legal_move_count()).unwrap_or(1);
        let lines = engine.supported_lines(wanted_lines).min(legal.max(1));

        if let Err(error) = engine.go(&position, lines, limit).await {
            return self.search_failed(task, error);
        }

        let mut collector = Collector::new(position, lines as usize);
        let mut deadline = limit.map(|l| Instant::now() + l.time + QUERY_GRACE);
        let mut stopping = false;
        let mut interrupted = false;
        let mut last_publish: Option<Instant> = None;
        let mut publish_at: Option<Instant> = None;

        loop {
            let Some(engine) = self.engine.as_mut() else {
                return;
            };
            let event = tokio::select! {
                message = engine.next_message() => Event::Engine(message),
                command = self.commands.recv(), if !self.closing => Event::Command(command),
                () = cancelled(&mut task), if !stopping => Event::Cancelled,
                () = at(deadline) => Event::Deadline,
                () = at(publish_at) => Event::Publish,
            };

            let mut stop = false;
            match event {
                Event::Engine(Some(Message::Info(info))) => {
                    if collector.push(info) && matches!(task, Task::Live(_)) {
                        let due = last_publish.map_or_else(Instant::now, |t| t + PUBLISH_INTERVAL);
                        publish_at.get_or_insert(due);
                    }
                }
                Event::Engine(Some(Message::BestMove)) => break,
                Event::Engine(Some(_)) => {}
                Event::Engine(None) => {
                    let error = engine.exit_error().await;
                    return self.search_failed(task, error);
                }
                Event::Publish => {
                    publish_at = None;
                    last_publish = Some(Instant::now());
                    if let Task::Live(id) = task {
                        self.publish_live(id, &collector);
                    }
                }
                Event::Command(command) => {
                    self.accept(command);
                    stop = self.closing
                        || self.restart
                        || match task {
                            Task::Live(id) => {
                                !self.queries.is_empty() || self.runnable_live() != Some(id)
                            }
                            Task::Query(_) => false,
                        };
                    interrupted |= stop;
                }
                Event::Cancelled => {
                    stop = true;
                    interrupted = true;
                }
                Event::Deadline if stopping => {
                    return self.search_failed(task, EngineError::Unresponsive);
                }
                Event::Deadline => stop = true,
            }

            if stop && !stopping {
                stopping = true;
                deadline = Some(Instant::now() + STOP_TIMEOUT);
                let Some(engine) = self.engine.as_mut() else {
                    return;
                };
                if let Err(error) = engine.stop().await {
                    return self.search_failed(task, error);
                }
            }
        }

        match task {
            Task::Live(id) => {
                self.publish_live(id, &collector);
                if let Some(live) = self.live.as_mut().filter(|l| l.id == id) {
                    // Without a stop from us, searching again would only repeat this.
                    live.finished = !stopping;
                }
            }
            Task::Query(pending) => {
                let result = collector
                    .snapshot()
                    .map(Arc::new)
                    .ok_or(AnalyzerError::NoResult);
                if let (Ok(analysis), false) = (&result, interrupted) {
                    self.cache.insert(&pending.query, Arc::clone(analysis));
                }
                let _ = pending.reply.send(result);
            }
        }
    }

    /// A query is not repeated, since its position may be what broke the engine.
    /// Live analysis is tried again after the restart.
    fn search_failed(&mut self, task: Task, error: EngineError) {
        if let Task::Query(pending) = task {
            let _ = pending.reply.send(Err(error.clone().into()));
        }
        self.engine_failed(error);
    }

    fn publish_live(&mut self, id: u64, collector: &Collector) {
        let Some(live) = self.live.as_mut().filter(|l| l.id == id) else {
            return;
        };
        let Some(analysis) = collector.snapshot() else {
            return;
        };
        // A resumed search starts at depth 1 again. Keep the deeper result until
        // it has caught up.
        if live.best.as_ref().is_some_and(|b| b.depth > analysis.depth) {
            return;
        }
        let analysis = Arc::new(analysis);
        live.best = Some(Arc::clone(&analysis));
        self.live_tx.send_replace(LiveUpdate {
            id,
            analysis: Some(analysis),
        });
    }
}

/// Completes when nobody waits for the task any more.
async fn cancelled(task: &mut Task) {
    match task {
        Task::Query(pending) => pending.reply.closed().await,
        Task::Live(_) => std::future::pending().await,
    }
}

async fn at(time: Option<Instant>) {
    match time {
        Some(time) => sleep_until(time).await,
        None => std::future::pending().await,
    }
}

/// Recent query results, oldest first.
#[derive(Default)]
struct Cache {
    entries: VecDeque<CacheEntry>,
}

struct CacheEntry {
    /// Includes the move history, which affects the evaluation.
    position: String,
    lines: u32,
    time: Duration,
    depth: Option<u32>,
    analysis: Arc<Analysis>,
}

impl Cache {
    fn get(&self, query: &Query) -> Option<Arc<Analysis>> {
        let position = query.position.uci_command();
        self.entries
            .iter()
            .find(|e| {
                e.position == position
                    && e.lines == query.lines
                    && e.depth == query.depth
                    && e.time >= query.time
            })
            .map(|e| Arc::clone(&e.analysis))
    }

    fn insert(&mut self, query: &Query, analysis: Arc<Analysis>) {
        if self.entries.len() >= CACHE_SIZE {
            self.entries.pop_front();
        }
        self.entries.push_back(CacheEntry {
            position: query.position.uci_command(),
            lines: query.lines,
            time: query.time,
            depth: query.depth,
            analysis,
        });
    }
}
