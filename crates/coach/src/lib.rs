//! Everything between the chess code and an LLM.
//!
//! [`ToolServer`] offers chess tools over MCP. Each question is tied to one
//! position, so the tools keep answering for that position even if the user
//! moves on. [`check_lines`] replays the lines an answer quotes.

mod lines;
mod question;
mod server;
mod tools;
mod wording;

pub use lines::{Part, Problem, QuotedLine, check_lines};
pub use question::Question;
pub use server::{Ticket, ToolServer};
