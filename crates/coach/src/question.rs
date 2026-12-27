use std::{sync::Arc, time::Duration};

use chess_core::GamePosition;
use uci::{Analysis, Analyzer, AnalyzerError, Query};

/// Everything the tools need to answer for one question.
///
/// The position never changes. The user may move on in the meantime, but the
/// tools keep talking about the position the question was asked in.
#[derive(Debug, Clone)]
pub struct Question {
    pub position: GamePosition,
    pub analyzer: Analyzer,
    /// Thinking time for the position itself.
    pub analysis_time: Duration,
    /// Thinking time for each move or line the LLM asks about.
    pub what_if_time: Duration,
    /// Number of best lines to report for the position itself.
    pub lines: u32,
}

impl Question {
    pub fn new(position: GamePosition, analyzer: Analyzer) -> Self {
        Self {
            position,
            analyzer,
            analysis_time: Duration::from_secs(2),
            what_if_time: Duration::from_secs(1),
            lines: 3,
        }
    }

    /// The engine's view of the position. Asking again is free, because the
    /// analyzer remembers results.
    pub async fn analysis(&self) -> Result<Arc<Analysis>, AnalyzerError> {
        self.search(&self.position, self.lines, self.analysis_time)
            .await
    }

    pub(crate) async fn what_if(
        &self,
        position: &GamePosition,
    ) -> Result<Arc<Analysis>, AnalyzerError> {
        self.search(position, 1, self.what_if_time).await
    }

    async fn search(
        &self,
        position: &GamePosition,
        lines: u32,
        time: Duration,
    ) -> Result<Arc<Analysis>, AnalyzerError> {
        self.analyzer
            .query(Query {
                position: position.clone(),
                lines,
                time,
                depth: None,
            })
            .await
    }
}
