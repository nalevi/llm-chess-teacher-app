//! Turns a position into statements the coach can rely on.
//!
//! These facts are static: they describe the board as it stands and do not
//! search ahead. Whether a move is good is for the engine to say.

mod describe;
mod exchange;
#[cfg(test)]
mod tests;

use serde::{Serialize, Serializer, ser::SerializeStruct};
use shakmaty::{
    Bitboard, Board, CastlingSide, Chess, Color, File, Position, Role, Square,
    attacks::{attacks, between, king_attacks},
};

use crate::{GameOver, GamePosition};

/// Up to this much non-pawn material on each side counts as an endgame.
const ENDGAME_MATERIAL: u32 = 13;
/// With this many knights and bishops still at home it is the opening.
const OPENING_MINORS_AT_HOME: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PositionFacts {
    #[serde(serialize_with = "color")]
    pub side_to_move: Color,
    pub game_over: Option<GameOver>,
    pub phase: Phase,
    pub material: Material,
    /// Pieces giving check to the side to move.
    pub checkers: Vec<PieceAt>,
    /// Pieces that captures on their square would win material from. Empty once
    /// the game is over.
    pub hanging: Vec<Hanging>,
    pub pins: Vec<Pin>,
    pub pawns: Sides<PawnFacts>,
    /// Files without any pawns.
    pub open_files: Vec<char>,
    pub kings: Sides<KingFacts>,
}

/// One value for each side.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Sides<T> {
    pub white: T,
    pub black: T,
}

impl<T> Sides<T> {
    fn new(mut f: impl FnMut(Color) -> T) -> Self {
        Self {
            white: f(Color::White),
            black: f(Color::Black),
        }
    }

    pub fn get(&self, side: Color) -> &T {
        match side {
            Color::White => &self.white,
            Color::Black => &self.black,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Opening,
    Middlegame,
    Endgame,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PieceAt {
    pub side: Color,
    pub role: Role,
    pub square: Square,
}

impl Serialize for PieceAt {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut s = serializer.serialize_struct("PieceAt", 3)?;
        s.serialize_field("side", side_name(self.side))?;
        s.serialize_field("piece", role_name(self.role))?;
        s.serialize_field("square", &self.square.to_string())?;
        s.end()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Material {
    pub white: PieceCounts,
    pub black: PieceCounts,
    /// In pawns, with the usual 1-3-3-5-9 values, from White's point of view.
    pub balance: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct PieceCounts {
    pub pawns: u32,
    pub knights: u32,
    pub bishops: u32,
    pub rooks: u32,
    pub queens: u32,
    /// Has bishops on both square colours.
    pub bishop_pair: bool,
}

/// A piece that loses material if the opponent captures it.
///
/// Decided by playing out the captures on that square, cheapest piece first.
/// Checks and pins against the king are respected. Moves elsewhere on the board
/// are not considered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Hanging {
    pub piece: PieceAt,
    /// The opponent's cheapest piece that can start the captures.
    pub attacker: PieceAt,
    /// What the opponent wins, in pawns.
    pub loss: i32,
    /// Whether the capture can be answered on the same square.
    pub defended: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Pin {
    pub pinned: PieceAt,
    pub pinned_by: PieceAt,
    /// The more valuable piece behind. If it is the king, leaving the line is
    /// illegal, otherwise it only costs material.
    pub shielded: PieceAt,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PawnFacts {
    /// No enemy pawn can stop or capture it on its way.
    #[serde(serialize_with = "squares")]
    pub passed: Vec<Square>,
    /// No own pawn on a neighbouring file.
    #[serde(serialize_with = "squares")]
    pub isolated: Vec<Square>,
    /// Files with more than one own pawn.
    pub doubled_files: Vec<char>,
    /// Files with enemy pawns but no own ones.
    pub half_open_files: Vec<char>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct KingFacts {
    #[serde(serialize_with = "square")]
    pub square: Square,
    /// Castling rights; castling may still be blocked at the moment.
    pub may_castle_kingside: bool,
    pub may_castle_queenside: bool,
    /// Own pawns one or two ranks ahead, on the king's file and its neighbours.
    #[serde(serialize_with = "squares")]
    pub shield: Vec<Square>,
    /// Of those files, the ones without any own pawn.
    pub files_without_pawn: Vec<char>,
    /// Enemy pieces, not pawns, that attack the king or a square next to it.
    pub attackers: Vec<PieceAt>,
}

impl GamePosition {
    pub fn facts(&self) -> PositionFacts {
        let position = self.chess();
        let board = position.board();
        let game_over = self.game_over();
        PositionFacts {
            side_to_move: position.turn(),
            game_over,
            phase: phase(board),
            material: material(board),
            checkers: pieces(board, position.checkers()),
            hanging: if game_over.is_some() {
                Vec::new()
            } else {
                hanging(position)
            },
            pins: pins(board),
            pawns: Sides::new(|side| pawn_facts(board, side)),
            open_files: files(|f| (board.pawns() & f).is_empty()),
            kings: Sides::new(|side| king_facts(position, side)),
        }
    }
}

fn value(role: Role) -> i32 {
    match role {
        Role::Pawn => 1,
        Role::Knight | Role::Bishop => 3,
        Role::Rook => 5,
        Role::Queen => 9,
        // Never captured; only has to be worth more than anything else.
        Role::King => 100,
    }
}

fn piece_at(board: &Board, square: Square) -> Option<PieceAt> {
    board.piece_at(square).map(|p| PieceAt {
        side: p.color,
        role: p.role,
        square,
    })
}

fn pieces(board: &Board, squares: Bitboard) -> Vec<PieceAt> {
    squares
        .into_iter()
        .filter_map(|s| piece_at(board, s))
        .collect()
}

fn files(mut wanted: impl FnMut(Bitboard) -> bool) -> Vec<char> {
    File::ALL
        .into_iter()
        .filter(|f| wanted(Bitboard::from_file(*f)))
        .map(File::char)
        .collect()
}

fn phase(board: &Board) -> Phase {
    let non_pawn = |side| -> u32 {
        let m = board.material_side(side);
        u32::from(m.knight + m.bishop) * 3 + u32::from(m.rook) * 5 + u32::from(m.queen) * 9
    };
    if Color::ALL.iter().all(|c| non_pawn(*c) <= ENDGAME_MATERIAL) {
        return Phase::Endgame;
    }
    let start = Board::new();
    let at_home = (board.knights() & start.knights() | board.bishops() & start.bishops())
        & (board.white() & start.white() | board.black() & start.black());
    if at_home.count() >= OPENING_MINORS_AT_HOME {
        Phase::Opening
    } else {
        Phase::Middlegame
    }
}

fn material(board: &Board) -> Material {
    let counts = |side| {
        let m = board.material_side(side);
        let bishops = board.bishops() & board.by_color(side);
        PieceCounts {
            pawns: m.pawn.into(),
            knights: m.knight.into(),
            bishops: m.bishop.into(),
            rooks: m.rook.into(),
            queens: m.queen.into(),
            bishop_pair: bishops.into_iter().any(Square::is_light)
                && bishops.into_iter().any(Square::is_dark),
        }
    };
    let balance = board
        .iter()
        .filter(|(_, p)| p.role != Role::King)
        .map(|(_, p)| p.color.fold_wb(1, -1) * value(p.role))
        .sum();
    Material {
        white: counts(Color::White),
        black: counts(Color::Black),
        balance,
    }
}

fn hanging(position: &Chess) -> Vec<Hanging> {
    let board = position.board();
    let mut result = Vec::new();
    for square in board.occupied().without(board.kings()) {
        let Some(piece) = piece_at(board, square) else {
            continue;
        };
        // The side to move must deal with a check now. When we look at what the
        // opponent threatens, that has happened already.
        let answered = if piece.side == position.turn() {
            position.checkers()
        } else {
            Bitboard::EMPTY
        };
        let Some(capture) = exchange::best_capture(board, square, !piece.side, answered) else {
            continue;
        };
        let Some(attacker) = piece_at(board, capture.from) else {
            continue;
        };
        if capture.gain > 0 {
            result.push(Hanging {
                piece,
                attacker,
                loss: capture.gain,
                defended: capture.can_be_answered,
            });
        }
    }
    result
}

fn pins(board: &Board) -> Vec<Pin> {
    let mut result = Vec::new();
    for slider in pieces(board, board.sliders()) {
        let side = !slider.side;
        let line = |square| {
            let piece = slider.role.of(slider.side);
            attacks(slider.square, piece, Bitboard::EMPTY).contains(square)
        };
        let targets = board.by_color(side) & (board.kings() | board.rooks_and_queens());
        for shielded in pieces(board, targets) {
            if !line(shielded.square) {
                continue;
            }
            let blockers = between(slider.square, shielded.square) & board.occupied();
            let Some(pinned) = blockers.single_square().and_then(|s| piece_at(board, s)) else {
                continue;
            };
            if pinned.side == side
                && (shielded.role == Role::King || costly_pin(board, slider, pinned, shielded))
            {
                result.push(Pin {
                    pinned,
                    pinned_by: slider,
                    shielded,
                });
            }
        }
    }
    result
}

/// A pin against a piece other than the king is only worth mentioning if moving
/// away would really cost something. Pinned pawns are left out as noise.
fn costly_pin(board: &Board, slider: PieceAt, pinned: PieceAt, shielded: PieceAt) -> bool {
    pinned.role != Role::Pawn
        && value(shielded.role) > value(pinned.role)
        && value(shielded.role) > value(slider.role)
        && !board.attacks_from(pinned.square).contains(slider.square)
}

/// The file of a square and the files next to it.
fn nearby_files(square: Square) -> Bitboard {
    File::ALL
        .into_iter()
        .filter(|f| f.distance(square.file()) <= 1)
        .fold(Bitboard::EMPTY, |all, f| all | Bitboard::from_file(f))
}

/// How many ranks `to` lies ahead of `from`, seen from `side`.
fn ranks_ahead(side: Color, from: Square, to: Square) -> i32 {
    side.fold_wb(1, -1) * (i32::from(to.rank()) - i32::from(from.rank()))
}

fn pawn_facts(board: &Board, side: Color) -> PawnFacts {
    let own = board.pawns() & board.by_color(side);
    let enemy = board.pawns() & board.by_color(!side);
    let passed = |pawn: Square| {
        let ahead = |s: Square| ranks_ahead(side, pawn, s) > 0;
        !(enemy & nearby_files(pawn)).into_iter().any(ahead)
            && !(own & Bitboard::from_file(pawn.file()))
                .into_iter()
                .any(ahead)
    };
    let isolated = |pawn: Square| {
        let neighbours = nearby_files(pawn) & !Bitboard::from_file(pawn.file());
        (own & neighbours).is_empty()
    };
    PawnFacts {
        passed: own.into_iter().filter(|p| passed(*p)).collect(),
        isolated: own.into_iter().filter(|p| isolated(*p)).collect(),
        doubled_files: files(|f| (own & f).count() > 1),
        half_open_files: files(|f| (own & f).is_empty() && (enemy & f).any()),
    }
}

fn king_facts(position: &Chess, side: Color) -> KingFacts {
    let board = position.board();
    let king = board
        .king_of(side)
        .expect("legal positions have both kings");
    let own_pawns = board.pawns() & board.by_color(side);
    let nearby = nearby_files(king);
    let zone = king_attacks(king).with(king);
    let enemies = board.by_color(!side) & !board.pawns() & !board.kings();
    KingFacts {
        square: king,
        may_castle_kingside: position.castles().has(side, CastlingSide::KingSide),
        may_castle_queenside: position.castles().has(side, CastlingSide::QueenSide),
        shield: (own_pawns & nearby)
            .into_iter()
            .filter(|p| (1..=2).contains(&ranks_ahead(side, king, *p)))
            .collect(),
        files_without_pawn: files(|f| (nearby & f).any() && (own_pawns & f).is_empty()),
        attackers: pieces(board, enemies)
            .into_iter()
            .filter(|p| (board.attacks_from(p.square) & zone).any())
            .collect(),
    }
}

fn side_name(side: Color) -> &'static str {
    side.fold_wb("white", "black")
}

fn role_name(role: Role) -> &'static str {
    match role {
        Role::Pawn => "pawn",
        Role::Knight => "knight",
        Role::Bishop => "bishop",
        Role::Rook => "rook",
        Role::Queen => "queen",
        Role::King => "king",
    }
}

pub(crate) fn color<S: Serializer>(side: &Color, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(side_name(*side))
}

pub(crate) fn square<S: Serializer>(square: &Square, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.collect_str(square)
}

fn squares<S: Serializer>(squares: &[Square], serializer: S) -> Result<S::Ok, S::Error> {
    serializer.collect_seq(squares.iter().map(ToString::to_string))
}
