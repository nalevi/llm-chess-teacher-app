//! Chess positions, moves and notation.
//!
//! This crate knows the rules of chess but nothing about engines, LLMs or the
//! UI. All text from outside (FEN, moves) is validated here, so the rest of the
//! app only ever handles legal positions.

mod position;

pub use position::{FenError, GameOver, GamePosition, MoveError};
pub use shakmaty::Color;
