//! What every LLM backend has in common.

use std::time::Duration;

use serde_json::Value;
use thiserror::Error;
use tokio::{sync::mpsc, task::JoinHandle};

/// Something that can answer a prompt with the help of our tools.
pub trait Backend: Send + Sync {
    /// Starts answering. Must be called inside a Tokio runtime.
    fn ask(&self, prompt: Prompt, tools: ToolAccess) -> Answer;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prompt {
    /// Who the LLM is and which rules it follows.
    pub system: String,
    /// The position and the question.
    pub question: String,
}

/// Where the tools are and how to get in.
#[derive(Clone)]
pub struct ToolAccess {
    pub url: String,
    pub token: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// The next piece of the answer.
    Text(String),
    ToolCall {
        name: String,
        input: Value,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum BackendError {
    #[error("could not start {program}: {reason}")]
    Start { program: String, reason: String },
    #[error("could not write the temporary files for the LLM: {0}")]
    Setup(String),
    #[error("Claude Code is not signed in; run `claude auth login`")]
    NotSignedIn,
    #[error(
        "Claude Code would use an API key ({0}) instead of your subscription, so nothing was asked"
    )]
    ApiKeyInUse(String),
    #[error("your Claude usage limit is reached{}", resets(.resets_in))]
    LimitReached { resets_in: Option<Duration> },
    #[error("the LLM could not reach the chess tools, so nothing was asked")]
    ToolsUnavailable,
    #[error("the LLM has tools it should not have: {}", .0.join(", "))]
    UnexpectedTools(Vec<String>),
    #[error("no complete answer after {} seconds", .0.as_secs())]
    Timeout(Duration),
    #[error("the LLM failed: {0}")]
    Failed(String),
}

fn resets(resets_in: &Option<Duration>) -> String {
    match resets_in.map(|d| d.as_secs().div_ceil(60)) {
        None => String::new(),
        Some(minutes @ 0..=90) => format!("; it resets in about {minutes} minutes"),
        Some(minutes) => format!("; it resets in about {} hours", minutes.div_ceil(60)),
    }
}

/// A running answer. Dropping it stops the LLM.
#[derive(Debug)]
pub struct Answer {
    events: mpsc::Receiver<Result<Event, BackendError>>,
    task: JoinHandle<()>,
}

impl Answer {
    /// `task` must send to the other end of `events` and close it when done.
    pub fn new(events: mpsc::Receiver<Result<Event, BackendError>>, task: JoinHandle<()>) -> Self {
        Self { events, task }
    }

    /// `None` when the answer is complete. An error is always the last item.
    pub async fn next(&mut self) -> Option<Result<Event, BackendError>> {
        self.events.recv().await
    }

    /// Like dropping it, but waits until the LLM has been stopped.
    pub async fn stop(mut self) {
        self.task.abort();
        let _ = (&mut self.task).await;
    }
}

impl Drop for Answer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_when_the_limit_resets() {
        let text = |secs: Option<u64>| {
            BackendError::LimitReached {
                resets_in: secs.map(Duration::from_secs),
            }
            .to_string()
        };
        assert_eq!(text(None), "your Claude usage limit is reached");
        assert!(text(Some(61)).ends_with("in about 2 minutes"));
        assert!(text(Some(3 * 3600)).ends_with("in about 3 hours"));
    }
}
