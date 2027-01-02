//! Everything between the chess code and an LLM.
//!
//! [`ToolServer`] offers chess tools over MCP. Each question is tied to one
//! position, so the tools keep answering for that position even if the user
//! moves on. [`Coach`] puts a question to an LLM [`Backend`] together with what
//! the engine says, and replays the lines the answer quotes.

mod backend;
mod claude_code;
mod coach;
mod lines;
mod prompt;
mod question;
mod server;
mod tools;
mod wording;

pub use backend::{Answer, Backend, BackendError, Event, Prompt, ToolAccess};
pub use claude_code::ClaudeCode;
pub use coach::{Coach, CoachAnswer, CoachError, CoachEvent};
pub use lines::{LineChecker, Part, Problem, QuotedLine, check_lines};
pub use prompt::{Exchange, Level};
pub use question::Question;
pub use server::{Ticket, ToolServer};
