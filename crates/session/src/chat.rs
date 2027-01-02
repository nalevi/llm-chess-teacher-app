use std::sync::{Arc, Weak};

use chess_core::GamePosition;
use coach::{
    Backend, Coach, CoachAnswer, CoachError, CoachEvent, Exchange, Level, Part, Problem, QuotedLine,
};
use serde::Serialize;
use serde_json::Value;
use thiserror::Error;
use tokio::{sync::oneshot, task::JoinHandle};
use uci::Analyzer;

use crate::{LineMove, Place, Session, Shared};

/// The longest question in characters. Far more than anyone types, but a pasted
/// book would use up the plan's limits.
const LONGEST_QUESTION: usize = 2000;
/// How many answered questions a new one can refer to.
const REMEMBERED: usize = 3;

/// The whole conversation about the current game, oldest question first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ChatView {
    pub entries: Vec<EntryView>,
}

/// A question with its answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EntryView {
    pub id: u64,
    /// The position the question is about. Lines in the answer start there.
    pub at: Place,
    /// The move that led there, `12... Nf6`. `None` for the start of the game.
    pub after: Option<String>,
    pub question: String,
    pub answer: Vec<PartView>,
    /// What the coach looked up with the engine.
    pub lookups: Vec<LookUp>,
    pub state: EntryState,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PartView {
    /// From the LLM, to be shown as plain text.
    Text { text: String },
    /// Can be played from the position of the question.
    Line { moves: Vec<LineMove> },
    /// A line that is not what the coach says it is.
    WrongLine { text: String, problem: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LookUp {
    pub tool: String,
    /// The moves or lines it asked about, if any. Not checked.
    pub lines: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum EntryState {
    /// The answer may still grow.
    Answering,
    Done,
    /// By the player. What had arrived stays.
    Stopped,
    Failed {
        message: String,
    },
}

/// Why a question was not asked at all.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum AskError {
    #[error("the question is empty")]
    Empty,
    #[error("the question is too long; {LONGEST_QUESTION} characters are allowed")]
    TooLong,
    #[error("the coach is still answering")]
    Busy,
    #[error("the board has changed, ask again")]
    Outdated,
    #[error("the coach needs a running engine")]
    NoEngine,
    #[error("{0}")]
    NoCoach(String),
}

/// Removes space around a question and checks its length.
pub(crate) fn tidy(question: &str) -> Result<&str, AskError> {
    match question.trim() {
        "" => Err(AskError::Empty),
        text if text.chars().count() > LONGEST_QUESTION => Err(AskError::TooLong),
        text => Ok(text),
    }
}

#[derive(Default)]
pub(crate) struct Chat {
    entries: Vec<Entry>,
    running: Option<Running>,
    /// Stopped tasks that may still be ending their `claude`.
    ending: Vec<JoinHandle<()>>,
    last_id: u64,
    changed: bool,
}

struct Entry {
    view: EntryView,
    position: GamePosition,
    answer: Vec<Part>,
}

struct Running {
    id: u64,
    /// Dropping it stops the answer.
    _stop: oneshot::Sender<()>,
    task: JoinHandle<()>,
}

impl Chat {
    pub fn is_busy(&self) -> bool {
        self.running.is_some()
    }

    /// Answered questions that a new one may refer to, oldest first.
    pub fn earlier(&self) -> Vec<Exchange> {
        let done = |e: &&Entry| e.view.state == EntryState::Done;
        let mut earlier: Vec<Exchange> = self
            .entries
            .iter()
            .rev()
            .filter(done)
            .take(REMEMBERED)
            .map(|entry| Exchange {
                position: entry.position.clone(),
                question: entry.view.question.clone(),
                answer: entry.answer.clone(),
            })
            .collect();
        earlier.reverse();
        earlier
    }

    /// Adds a question. `start` gets its ID and the signal to stop.
    pub fn begin(
        &mut self,
        at: Place,
        after: Option<String>,
        position: GamePosition,
        question: &str,
        start: impl FnOnce(u64, oneshot::Receiver<()>) -> JoinHandle<()>,
    ) {
        self.last_id += 1;
        let id = self.last_id;
        self.entries.push(Entry {
            view: EntryView {
                id,
                at,
                after,
                question: question.to_owned(),
                answer: Vec::new(),
                lookups: Vec::new(),
                state: EntryState::Answering,
            },
            position,
            answer: Vec::new(),
        });
        let (stop, stopped) = oneshot::channel();
        self.running = Some(Running {
            id,
            _stop: stop,
            task: start(id, stopped),
        });
        self.changed = true;
    }

    /// Stops the running answer, if there is one. Its task ends a little later.
    pub fn stop(&mut self, state: EntryState) {
        if let Some(running) = self.running.take() {
            self.end_entry(running.id, state);
            self.ending.retain(|task| !task.is_finished());
            self.ending.push(running.task);
        }
    }

    /// The stopped tasks, to wait for their end.
    pub fn take_ending(&mut self) -> Vec<JoinHandle<()>> {
        std::mem::take(&mut self.ending)
    }

    pub fn clear(&mut self) {
        self.stop(EntryState::Stopped);
        self.entries.clear();
        self.changed = true;
    }

    /// The conversation, if it is not the same as last time.
    pub fn news(&mut self) -> Option<ChatView> {
        std::mem::take(&mut self.changed).then(|| ChatView {
            entries: self.entries.iter().map(|e| e.view.clone()).collect(),
        })
    }

    /// Takes over a piece of an answer, unless it has been stopped.
    fn add(&mut self, id: u64, event: CoachEvent) {
        if !self.is_running(id) {
            return;
        }
        let Some(entry) = self.entries.iter_mut().find(|e| e.view.id == id) else {
            return;
        };
        match event {
            CoachEvent::Part(part) => entry.add(part),
            CoachEvent::ToolCall { name, input } => entry.view.lookups.push(look_up(name, &input)),
        }
        self.changed = true;
    }

    fn end(&mut self, id: u64, state: EntryState) {
        if self.is_running(id) {
            self.running = None;
            self.end_entry(id, state);
        }
    }

    fn is_running(&self, id: u64) -> bool {
        self.running.as_ref().is_some_and(|r| r.id == id)
    }

    fn end_entry(&mut self, id: u64, state: EntryState) {
        if let Some(entry) = self.entries.iter_mut().find(|e| e.view.id == id) {
            entry.view.state = state;
        }
        self.changed = true;
    }
}

impl Entry {
    fn add(&mut self, part: Part) {
        let view = match &part {
            Part::Text(text) => {
                // Text arrives in small pieces.
                if let Some(PartView::Text { text: last }) = self.view.answer.last_mut() {
                    last.push_str(text);
                } else {
                    self.view.answer.push(PartView::Text { text: text.clone() });
                }
                None
            }
            Part::Line(line) => Some(line_view(&self.position, line)),
        };
        self.view.answer.extend(view);
        self.answer.push(part);
    }
}

fn line_view(position: &GamePosition, line: &QuotedLine) -> PartView {
    let problem = match &line.problem {
        None => match position.san_line_to_uci(&line.moves) {
            Ok(uci) => {
                let texts = position.numbered_moves(&line.moves);
                let moves = texts
                    .into_iter()
                    .zip(uci)
                    .map(|(text, uci)| LineMove { text, uci })
                    .collect();
                return PartView::Line { moves };
            }
            Err(error) => error.to_string(),
        },
        Some(Problem::Empty) => "no moves".to_owned(),
        Some(Problem::NotPlayable(m)) => format!("{m} cannot be played"),
        Some(Problem::WrongSign(m)) => format!("{m} is not check or mate as claimed"),
    };
    PartView::WrongLine {
        text: line.quoted.trim().to_owned(),
        problem,
    }
}

fn look_up(tool: String, input: &Value) -> LookUp {
    let lines = input["lines"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    LookUp { tool, lines }
}

/// One question on its way to the coach.
pub(crate) struct Job {
    pub backend: Arc<dyn Backend>,
    pub level: Level,
    pub analyzer: Analyzer,
    pub position: GamePosition,
    pub earlier: Vec<Exchange>,
    pub question: String,
}

impl Job {
    /// Puts the answer into the chat until it is complete or `stopped`. Does not
    /// keep the session alive.
    pub async fn run(self, shared: Weak<Shared>, id: u64, mut stopped: oneshot::Receiver<()>) {
        let fail = |message| EntryState::Failed { message };
        let started = tokio::select! {
            biased;
            _ = &mut stopped => return,
            started = self.start() => started,
        };
        // The coach has to live as long as its answer, because it runs the tools.
        let (_coach, mut answer) = match started {
            Ok(started) => started,
            Err(error) => {
                return change(&shared, |chat| chat.end(id, fail(error.to_string())));
            }
        };
        let end = loop {
            let event = tokio::select! {
                biased;
                _ = &mut stopped => return answer.stop().await,
                event = answer.next() => event,
            };
            match event {
                Some(Ok(event)) => change(&shared, |chat| chat.add(id, event)),
                Some(Err(error)) => break fail(error.to_string()),
                None => break EntryState::Done,
            }
        };
        change(&shared, |chat| chat.end(id, end));
    }

    async fn start(self) -> Result<(Coach, CoachAnswer), CoachError> {
        let mut coach = Coach::new(self.backend, self.analyzer).await?;
        coach.level = self.level;
        let answer = coach
            .ask(self.position, &self.earlier, &self.question)
            .await?;
        Ok((coach, answer))
    }
}

/// Does nothing if the session is gone.
fn change(shared: &Weak<Shared>, change: impl FnOnce(&mut Chat)) {
    if let Some(shared) = shared.upgrade() {
        Session { shared }.change(|state| change(&mut state.chat));
    }
}
