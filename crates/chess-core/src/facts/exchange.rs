//! Works out who wins material when pieces are traded on one square.

use shakmaty::{Bitboard, Board, Color, Rank, Role, Square};

use super::value;

pub(super) struct Capture {
    pub from: Square,
    /// Material won in pawns if both sides capture only while it pays.
    /// Negative if the capture loses material.
    pub gain: i32,
    /// The opponent can capture back on the same square.
    pub can_be_answered: bool,
}

/// The capture on `target` with the cheapest piece of `by` that may legally do
/// it. `answered` are checking pieces to be treated as dealt with, unless the
/// king itself moves.
pub(super) fn best_capture(
    board: &Board,
    target: Square,
    by: Color,
    answered: Bitboard,
) -> Option<Capture> {
    let victim = board.role_at(target)?;
    let mut attackers: Vec<(Square, Role)> = board
        .attacks_to(target, by, board.occupied())
        .into_iter()
        .filter_map(|s| Some((s, board.role_at(s)?)))
        .collect();
    attackers.sort_by_key(|(_, role)| value(*role));

    // Of equally cheap pieces, take the one that does best. Otherwise the result
    // would depend on where on the board they stand.
    attackers
        .chunk_by(|a, b| value(a.1) == value(b.1))
        .find_map(|equals| {
            equals
                .iter()
                .filter_map(|(from, role)| {
                    capture(board, target, by, answered, victim, *from, *role)
                })
                .max_by_key(|c| (c.gain, !c.can_be_answered))
        })
}

/// Plays one capture and the best reply to it. `None` if it is not legal.
fn capture(
    board: &Board,
    target: Square,
    by: Color,
    answered: Bitboard,
    victim: Role,
    from: Square,
    role: Role,
) -> Option<Capture> {
    let promotes = role == Role::Pawn && matches!(target.rank(), Rank::First | Rank::Eighth);
    let placed = if promotes { Role::Queen } else { role };
    let mut next = board.clone();
    next.discard_piece_at(from);
    next.set_piece_at(target, placed.of(by));

    let mut checkers = match next.king_of(by) {
        Some(king) => next.attacks_to(king, !by, next.occupied()),
        None => Bitboard::EMPTY,
    };
    if role != Role::King {
        checkers &= !answered;
    }
    if checkers.any() {
        return None;
    }

    let reply = best_capture(&next, target, !by, answered);
    let won = value(victim) + value(placed) - value(role);
    Some(Capture {
        from,
        gain: won - reply.as_ref().map_or(0, |r| r.gain.max(0)),
        can_be_answered: reply.is_some(),
    })
}
