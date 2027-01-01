//! Runs a UCI chess engine and schedules analysis on it.
//!
//! [`Analyzer`] is the entry point. It owns one engine process and shares it
//! between live analysis (runs until the position changes) and queries (short,
//! higher priority). Everything it returns is from White's point of view.

mod analysis;
mod engine;
mod find_program;
mod protocol;
mod scheduler;
mod score;

pub use analysis::{Analysis, AnalysisLine};
pub use engine::{EngineConfig, EngineError, EngineInfo};
pub use find_program::find_program;
pub use scheduler::{Analyzer, AnalyzerError, EngineStatus, LiveUpdate, Query};
pub use score::{Score, Wdl};
