use std::{io, sync::Arc, time::Duration};

use chess_core::GamePosition;
use serde_json::Value;
use thiserror::Error;
use uci::{Analyzer, AnalyzerError};

use crate::{
    backend::{Answer, Backend, BackendError, Event, ToolAccess},
    lines::{LineChecker, Part},
    prompt::{self, Exchange, Level},
    question::Question,
    server::{Ticket, ToolServer},
};

/// Answers questions about positions: analyses, asks the LLM and checks the
/// lines in its answer.
pub struct Coach {
    backend: Arc<dyn Backend>,
    analyzer: Analyzer,
    server: ToolServer,
    pub level: Level,
    /// Engine time for the position before the LLM is asked.
    pub analysis_time: Duration,
}

#[derive(Debug, Error)]
pub enum CoachError {
    #[error(transparent)]
    Analysis(#[from] AnalyzerError),
    #[error("could not start the chess tools: {0}")]
    Server(#[from] io::Error),
}

#[derive(Debug, Clone, PartialEq)]
pub enum CoachEvent {
    /// The next part of the answer. Lines have been checked.
    Part(Part),
    ToolCall {
        name: String,
        input: Value,
    },
}

impl Coach {
    pub async fn new(backend: Arc<dyn Backend>, analyzer: Analyzer) -> Result<Self, CoachError> {
        Ok(Self {
            backend,
            analyzer,
            server: ToolServer::start().await?,
            level: Level::default(),
            analysis_time: Duration::from_secs(2),
        })
    }

    /// `earlier` are questions and answers that this one may refer to, oldest
    /// first.
    pub async fn ask(
        &self,
        position: GamePosition,
        earlier: &[Exchange],
        text: &str,
    ) -> Result<CoachAnswer, CoachError> {
        let checker = LineChecker::new(position.clone());
        let mut question = Question::new(position, self.analyzer.clone());
        question.analysis_time = self.analysis_time;
        let analysis = match question.position.game_over() {
            Some(_) => None,
            None => Some(question.analysis().await?),
        };
        let prompt = prompt::build(&question, analysis.as_deref(), self.level, earlier, text);
        let ticket = self.server.open(question)?;
        let access = ToolAccess {
            url: self.server.url(),
            token: ticket.token().to_owned(),
        };
        Ok(CoachAnswer {
            answer: self.backend.ask(prompt, access),
            checker,
            ready: Vec::new().into_iter(),
            error: None,
            ended: false,
            _ticket: ticket,
        })
    }
}

/// An answer as it arrives. Dropping it stops the LLM and closes its access to
/// the tools.
#[derive(Debug)]
pub struct CoachAnswer {
    answer: Answer,
    checker: LineChecker,
    ready: std::vec::IntoIter<Part>,
    /// Comes after everything in `ready`.
    error: Option<BackendError>,
    ended: bool,
    _ticket: Ticket,
}

impl CoachAnswer {
    /// `None` when the answer is complete. An error is always the last item.
    pub async fn next(&mut self) -> Option<Result<CoachEvent, BackendError>> {
        loop {
            if let Some(part) = self.ready.next() {
                return Some(Ok(CoachEvent::Part(part)));
            }
            if self.ended {
                return self.error.take().map(Err);
            }
            match self.answer.next().await {
                Some(Ok(Event::Text(text))) => {
                    self.ready = self.checker.push(&text).into_iter();
                }
                Some(Ok(Event::ToolCall { name, input })) => {
                    return Some(Ok(CoachEvent::ToolCall { name, input }));
                }
                end => {
                    self.ended = true;
                    self.error = end.and_then(Result::err);
                    self.ready = self.checker.finish().into_iter();
                }
            }
        }
    }

    /// Like dropping it, but waits until the LLM has been stopped.
    pub async fn stop(self) {
        self.answer.stop().await;
    }
}
