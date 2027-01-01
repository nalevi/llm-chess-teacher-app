//! The state behind the app window, without any window.
//!
//! [`Session`] owns the game and the engine. After every change it publishes a
//! complete [`View`]. The window only draws the latest one, so it can never mix
//! the analysis of one position with the board of another.

mod view;

use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use chess_core::{GameTree, MoveError, NodeId};
use thiserror::Error;
use tokio::sync::watch;
use uci::{Analysis, Analyzer, EngineConfig, EngineStatus, LiveUpdate};

pub use view::{AnalysisView, EngineView, GameResult, GameView, LineView, View};

/// Alternative moves shown for the current position.
const LINES: u32 = 3;

/// Cheap to clone; all clones are the same session.
#[derive(Clone)]
pub struct Session {
    shared: Arc<Shared>,
}

struct Shared {
    state: Mutex<State>,
    views: watch::Sender<View>,
    closing: watch::Sender<bool>,
    /// Held while the engine starts, so that a shutdown can wait for the end of it.
    starting: tokio::sync::Mutex<()>,
}

struct State {
    game: GameTree,
    engine: EngineView,
    analyzer: Option<Analyzer>,
    /// The live analysis that belongs to the current position.
    live_id: u64,
    analysis: Option<Arc<Analysis>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum PlayError {
    /// The move was made on a board that has changed since.
    #[error("the board has changed, try again")]
    Outdated,
    #[error(transparent)]
    Move(#[from] MoveError),
}

impl Session {
    /// A new game, still without an engine.
    pub fn new() -> Self {
        let state = State {
            game: GameTree::default(),
            engine: EngineView::Starting,
            analyzer: None,
            live_id: 0,
            analysis: None,
        };
        let (views, _) = watch::channel(state.view());
        Self {
            shared: Arc::new(Shared {
                state: Mutex::new(state),
                views,
                closing: watch::Sender::new(false),
                starting: tokio::sync::Mutex::new(()),
            }),
        }
    }

    /// Always holds the latest view.
    pub fn views(&self) -> watch::Receiver<View> {
        self.shared.views.subscribe()
    }

    /// Plays a move in UCI or SAN. `at` is the position the player saw.
    pub fn play(&self, at: NodeId, input: &str) -> Result<(), PlayError> {
        self.change(|state| {
            if state.game.current() != at {
                return Err(PlayError::Outdated);
            }
            state.game.play(input)?;
            state.analyse();
            Ok(())
        })
    }

    /// Starts the engine and analyses the current position from then on.
    /// Problems show up in the view. Call this once.
    pub async fn start_engine(&self, config: EngineConfig) {
        let _starting = self.shared.starting.lock().await;
        let mut closing = self.shared.closing.subscribe();
        let started = tokio::select! {
            biased;
            _ = closing.wait_for(|closing| *closing) => return,
            started = Analyzer::start(config) => started,
        };
        let analyzer = match started {
            Ok(analyzer) => analyzer,
            Err(error) => return self.engine_unavailable(error.to_string()),
        };
        let live = analyzer.live_updates();
        let status = analyzer.status();
        self.change(|state| {
            state.engine = EngineView::Ready {
                name: analyzer.engine_info().name.clone(),
            };
            state.analyzer = Some(analyzer);
            state.analyse();
        });
        tokio::spawn(Self::follow(Arc::downgrade(&self.shared), live, status));
    }

    /// Shows why there is no engine. The board works without one.
    pub fn engine_unavailable(&self, message: String) {
        self.change(|state| state.engine = EngineView::Failed { message });
    }

    /// Ends the engine process and waits until it is gone. No engine can be
    /// started afterwards.
    pub async fn shutdown(&self) {
        self.shared.closing.send_replace(true);
        let _starting = self.shared.starting.lock().await;
        let analyzer = self.state().analyzer.take();
        if let Some(analyzer) = analyzer {
            analyzer.shutdown().await;
        }
    }

    /// Takes over what the engine reports, until it is shut down. Does not keep
    /// the session alive, because the session keeps the engine alive.
    async fn follow(
        shared: Weak<Shared>,
        mut live: watch::Receiver<LiveUpdate>,
        mut status: watch::Receiver<EngineStatus>,
    ) {
        loop {
            let open = tokio::select! {
                changed = live.changed() => changed.is_ok(),
                changed = status.changed() => changed.is_ok(),
            };
            if !open {
                return;
            }
            let update = live.borrow_and_update().clone();
            let status = status.borrow_and_update().clone();
            let Some(shared) = shared.upgrade() else {
                return;
            };
            Self { shared }.change(|state| state.report(update, status));
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        // Every change leaves the state usable, even if it panicked.
        self.shared
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Changes the state and publishes the result. Views are published under the
    /// lock, so they come in the right order.
    fn change<T>(&self, change: impl FnOnce(&mut State) -> T) -> T {
        let mut state = self.state();
        let result = change(&mut state);
        let view = state.view();
        self.shared.views.send_if_modified(|last| {
            let modified = *last != view;
            *last = view;
            modified
        });
        result
    }
}

impl Default for Session {
    fn default() -> Self {
        Self::new()
    }
}

impl State {
    /// Points the engine at the current position.
    fn analyse(&mut self) {
        self.analysis = None;
        let Some(analyzer) = &self.analyzer else {
            return;
        };
        let position = self.game.position();
        if position.game_over().is_some() {
            analyzer.stop_live();
        } else {
            self.live_id = analyzer.set_live(position.clone(), LINES);
        }
    }

    fn report(&mut self, update: LiveUpdate, status: EngineStatus) {
        let over = self.game.position().game_over().is_some();
        if update.id == self.live_id && !over {
            self.analysis = update.analysis;
        }
        let name = || match &self.analyzer {
            Some(analyzer) => analyzer.engine_info().name.clone(),
            None => String::new(),
        };
        self.engine = match status {
            EngineStatus::Ready => EngineView::Ready { name: name() },
            EngineStatus::Restarting(error) => EngineView::Restarting {
                message: error.to_string(),
            },
            EngineStatus::Failed(error) => EngineView::Failed {
                message: error.to_string(),
            },
        };
    }

    fn view(&self) -> View {
        View::new(&self.game, &self.engine, self.analysis.as_deref())
    }
}
