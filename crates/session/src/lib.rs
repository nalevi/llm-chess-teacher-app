//! The state behind the app window, without any window.
//!
//! [`Session`] owns the game and the engine. After every change it publishes a
//! complete [`View`]. The window only draws the latest one, so it can never mix
//! the analysis of one position with the board of another.

mod chat;
mod settings;
mod view;

use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use chess_core::{Color, FenError, GamePosition, GameTree, MoveError, TreeMove};
use coach::{Backend, Level};
use serde::Deserialize;
use thiserror::Error;
use tokio::sync::watch;
use uci::{Analysis, Analyzer, EngineConfig, EngineStatus, LiveUpdate};

pub use chat::{AskError, ChatView, EntryState, EntryView, LookUp, PartView};
use chat::{Chat, Job};
pub use settings::{MAX_LINES, Settings, SettingsFile};
pub use view::{AnalysisView, EngineView, GameResult, GameView, LineMove, LineView, Place, View};

/// Cheap to clone; all clones are the same session.
#[derive(Clone)]
pub struct Session {
    shared: Arc<Shared>,
}

struct Shared {
    state: Mutex<State>,
    views: watch::Sender<View>,
    /// Apart from `views`, because both change often but rarely together.
    chats: watch::Sender<ChatView>,
    /// Counts the engines asked for. `None` once the session is shut down.
    wanted: watch::Sender<Option<u64>>,
    /// Held while an engine is replaced, so that there is never more than one.
    replacing: tokio::sync::Mutex<()>,
}

struct State {
    game: GameTree,
    /// Changes with every new game.
    game_id: u64,
    line_count: u32,
    engine: EngineView,
    analyzer: Option<Analyzer>,
    /// Which of the engines asked for `analyzer` is.
    engine_number: u64,
    /// The live analysis that belongs to the current position. `None` if there
    /// is nothing to analyse.
    live_id: Option<u64>,
    analysis: Option<Arc<Analysis>>,
    chat: Chat,
    /// `Err` says why there is none.
    coach: Result<Arc<dyn Backend>, String>,
    level: Level,
}

/// A way through the game.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    Start,
    Back,
    Forward,
    End,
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
            game_id: 0,
            line_count: Settings::default().lines,
            engine: EngineView::Starting,
            analyzer: None,
            engine_number: 0,
            live_id: None,
            analysis: None,
            chat: Chat::default(),
            coach: Err("there is no coach yet".to_owned()),
            level: Level::default(),
        };
        let (views, _) = watch::channel(state.view());
        Self {
            shared: Arc::new(Shared {
                state: Mutex::new(state),
                views,
                chats: watch::Sender::new(ChatView::default()),
                wanted: watch::Sender::new(Some(0)),
                replacing: tokio::sync::Mutex::new(()),
            }),
        }
    }

    /// Always holds the latest view.
    pub fn views(&self) -> watch::Receiver<View> {
        self.shared.views.subscribe()
    }

    /// Always holds the latest conversation.
    pub fn chats(&self) -> watch::Receiver<ChatView> {
        self.shared.chats.subscribe()
    }

    /// Plays moves in UCI or SAN, all of them or none. `at` is the position the
    /// player saw.
    pub fn play<S: AsRef<str>>(&self, at: Place, moves: &[S]) -> Result<(), PlayError> {
        self.change(|state| {
            if state.place() != at {
                return Err(PlayError::Outdated);
            }
            state.play_from(at, moves)
        })
    }

    /// The same from any position of the game shown, for lines that start at an
    /// earlier question.
    pub fn play_from<S: AsRef<str>>(&self, from: Place, moves: &[S]) -> Result<(), PlayError> {
        self.change(|state| state.play_from(from, moves))
    }

    /// Goes to a position of the game shown.
    pub fn go_to(&self, to: Place) -> Result<(), PlayError> {
        self.change(|state| {
            let from = state.place();
            if to.game != from.game || !state.game.go_to(to.node) {
                return Err(PlayError::Outdated);
            }
            state.moved(from);
            Ok(())
        })
    }

    pub fn step(&self, step: Step) {
        self.change(|state| {
            let from = state.place();
            match step {
                Step::Start => state.game.to_start(),
                Step::Back => _ = state.game.back(),
                Step::Forward => _ = state.game.forward(),
                Step::End => state.game.to_end(),
            }
            state.moved(from);
        });
    }

    /// Replaces the game by a new one, from a position in FEN or from the usual
    /// start if the text is empty. The conversation ends with its game.
    pub fn new_game(&self, fen: &str) -> Result<(), FenError> {
        let start = match fen.trim() {
            "" => GamePosition::new(),
            fen => GamePosition::from_fen(fen)?,
        };
        self.change(|state| {
            let from = state.place();
            state.game = GameTree::new(&start);
            state.game_id += 1;
            state.chat.clear();
            state.moved(from);
        });
        Ok(())
    }

    /// Who answers questions from now on. `Err` says why nobody does.
    pub fn set_coach(&self, coach: Result<Arc<dyn Backend>, String>, level: Level) {
        self.change(|state| {
            state.coach = coach;
            state.level = level;
        });
    }

    /// Asks the coach about the position the player sees. The answer appears in
    /// [`Self::chats`]. Must be called inside a Tokio runtime.
    pub fn ask(&self, at: Place, question: &str) -> Result<(), AskError> {
        let question = chat::tidy(question)?;
        self.change(|state| {
            if state.chat.is_busy() {
                return Err(AskError::Busy);
            }
            if state.place() != at {
                return Err(AskError::Outdated);
            }
            let position = state.game.position().clone();
            let job = Job {
                backend: state.coach.clone().map_err(AskError::NoCoach)?,
                level: state.level,
                analyzer: state.analyzer.clone().ok_or(AskError::NoEngine)?,
                position: position.clone(),
                earlier: state.chat.earlier(),
                question: question.to_owned(),
            };
            let after = state.last_move();
            let shared = Arc::downgrade(&self.shared);
            state.chat.begin(at, after, position, question, |id, stop| {
                tokio::spawn(job.run(shared, id, stop))
            });
            Ok(())
        })
    }

    /// Stops the coach's answer, if there is one.
    pub fn stop_answer(&self) {
        self.change(|state| state.chat.stop(EntryState::Stopped));
    }

    /// How many alternative moves the engine shows.
    pub fn set_line_count(&self, count: u32) {
        let count = count.clamp(1, MAX_LINES);
        self.change(|state| {
            if state.line_count != count {
                state.line_count = count;
                state.analyse();
            }
        });
    }

    /// Ends the engine, if there is one, and starts this one. `Err` says why
    /// there is none to start; the board works without. Problems show up in the
    /// view. Only the last of several calls counts.
    pub async fn set_engine(&self, engine: Result<EngineConfig, String>) {
        let mut number = None;
        self.shared.wanted.send_modify(|wanted| {
            *wanted = wanted.map(|n| n + 1);
            number = *wanted;
        });
        let Some(number) = number else {
            return;
        };
        let _replacing = self.shared.replacing.lock().await;
        let mut wanted = self.shared.wanted.subscribe();
        if *wanted.borrow_and_update() != Some(number) {
            return;
        }
        let old = self.change(|state| {
            // The coach's tools use the old engine.
            state.chat.stop(EntryState::Failed {
                message: "the engine was replaced, ask again".to_owned(),
            });
            state.engine = EngineView::Starting;
            state.engine_number = number;
            state.live_id = None;
            state.analysis = None;
            state.analyzer.take()
        });
        if let Some(old) = old {
            old.shutdown().await;
        }
        let started = match engine {
            Ok(config) => tokio::select! {
                biased;
                _ = wanted.wait_for(|wanted| *wanted != Some(number)) => return,
                started = Analyzer::start(config) => started.map_err(|e| e.to_string()),
            },
            Err(message) => Err(message),
        };
        let analyzer = match started {
            Ok(analyzer) => analyzer,
            Err(message) => {
                return self.change(|state| state.engine = EngineView::Failed { message });
            }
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
        let shared = Arc::downgrade(&self.shared);
        tokio::spawn(Self::follow(shared, number, live, status));
    }

    /// Ends the coach's answers and the engine, and waits until their processes
    /// are gone. No engine or answer can be
    /// started afterwards.
    pub async fn shutdown(&self) {
        let answers = self.change(|state| {
            state.coach = Err("the session has ended".to_owned());
            state.chat.stop(EntryState::Stopped);
            state.chat.take_ending()
        });
        for answer in answers {
            let _ = answer.await;
        }
        self.shared.wanted.send_replace(None);
        let _replacing = self.shared.replacing.lock().await;
        let analyzer = self.state().analyzer.take();
        if let Some(analyzer) = analyzer {
            analyzer.shutdown().await;
        }
    }

    /// Takes over what the engine reports, until it is shut down. Does not keep
    /// the session alive, because the session keeps the engine alive.
    async fn follow(
        shared: Weak<Shared>,
        number: u64,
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
            Self { shared }.change(|state| {
                // A late word from an engine that has been replaced.
                if state.engine_number == number {
                    state.report(update, status);
                }
            });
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
        if let Some(chat) = state.chat.news() {
            self.shared.chats.send_replace(chat);
        }
        result
    }
}

impl Default for Session {
    fn default() -> Self {
        Self::new()
    }
}

impl State {
    fn place(&self) -> Place {
        Place {
            game: self.game_id,
            node: self.game.current(),
        }
    }

    /// The move that led to the current position, `12... Nf6`.
    fn last_move(&self) -> Option<String> {
        let current = self.game.current();
        let TreeMove {
            number, side, san, ..
        } = self.game.moves().into_iter().find(|m| m.id == current)?;
        let dots = if side == Color::White { "." } else { "..." };
        Some(format!("{number}{dots} {san}"))
    }

    /// Plays all moves or changes nothing.
    fn play_from<S: AsRef<str>>(&mut self, from: Place, moves: &[S]) -> Result<(), PlayError> {
        let mut game = self.game.clone();
        if from.game != self.game_id || !game.go_to(from.node) {
            return Err(PlayError::Outdated);
        }
        for m in moves {
            game.play(m.as_ref())?;
        }
        let before = self.place();
        self.game = game;
        self.moved(before);
        Ok(())
    }

    /// To be called after every change of place.
    fn moved(&mut self, from: Place) {
        if self.place() != from {
            self.analyse();
        }
    }

    /// Points the engine at the current position.
    fn analyse(&mut self) {
        self.analysis = None;
        self.live_id = None;
        let Some(analyzer) = &self.analyzer else {
            return;
        };
        let position = self.game.position();
        if position.game_over().is_some() {
            analyzer.stop_live();
        } else {
            self.live_id = Some(analyzer.set_live(position.clone(), self.line_count));
        }
    }

    fn report(&mut self, update: LiveUpdate, status: EngineStatus) {
        if Some(update.id) == self.live_id {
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
        View::new(
            self.game_id,
            &self.game,
            &self.engine,
            self.analysis.as_deref(),
            self.line_count,
        )
    }
}
