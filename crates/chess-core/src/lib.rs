//! Chess positions, moves and notation.
//!
//! This crate knows the rules of chess but nothing about engines, LLMs or the
//! UI. All text from outside (FEN, moves) is validated here, so the rest of the
//! app only ever handles legal positions.

mod facts;
mod position;
mod tree;

pub use facts::{
    Hanging, KingFacts, Material, PawnFacts, Phase, PieceAt, PieceCounts, Pin, PositionFacts, Sides,
};
pub use position::{BoardMove, FenError, GameOver, GamePosition, MoveError, split_moves};
pub use shakmaty::{Color, Role, Square};
pub use tree::{GameTree, NodeId, TreeMove};
