use serde::Serialize;
use shakmaty::{
    CastlingMode, Chess, Color, EnPassantMode, Move, Position, Square,
    fen::Fen,
    san::{San, SanPlus},
    uci::UciMove,
};
use thiserror::Error;

use crate::{PieceAt, facts};

/// A position together with the moves that led to it.
///
/// The history matters: an engine needs it to recognise repetitions.
#[derive(Debug, Clone, Default)]
pub struct GamePosition {
    /// FEN of the first position, or `None` for the standard starting position.
    start_fen: Option<String>,
    moves: Vec<UciMove>,
    current: Chess,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GameOver {
    Checkmate,
    Stalemate,
}

/// A legal move as it is made on a board, from one square to another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct BoardMove {
    #[serde(serialize_with = "facts::square")]
    pub from: Square,
    /// For castling, the square the king goes to.
    #[serde(serialize_with = "facts::square")]
    pub to: Square,
    /// The player has to choose a piece. It is added to the UCI move: `e7e8q`.
    pub promotion: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum FenError {
    #[error("not a valid FEN: {0}")]
    Syntax(String),
    #[error("the FEN describes an illegal position: {0}")]
    IllegalPosition(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum MoveError {
    #[error("\"{0}\" is not a move")]
    Syntax(String),
    #[error("{input} is not legal here; legal moves: {}", legal.join(", "))]
    Illegal { input: String, legal: Vec<String> },
    #[error("{0} is ambiguous, more than one piece can make this move")]
    Ambiguous(String),
}

impl GamePosition {
    /// The standard starting position.
    pub fn new() -> Self {
        Self::default()
    }

    /// Parses and validates a FEN. Illegal positions are rejected, because
    /// engines may crash or exit when given one.
    pub fn from_fen(fen: &str) -> Result<Self, FenError> {
        let fen: Fen = fen
            .trim()
            .parse()
            .map_err(|e: shakmaty::fen::ParseFenError| FenError::Syntax(e.to_string()))?;
        let current: Chess = fen
            .into_position(CastlingMode::Standard)
            .map_err(|e| FenError::IllegalPosition(e.to_string()))?;
        Ok(Self {
            start_fen: Some(render_fen(&current)),
            moves: Vec::new(),
            current,
        })
    }

    /// Plays one move given as SAN (`Nf3`) or UCI (`g1f3`). Returns it in SAN,
    /// with the correct check or mate sign.
    pub fn play(&mut self, input: &str) -> Result<String, MoveError> {
        let m = self.parse_move(input)?;
        let san = SanPlus::from_move(self.current.clone(), m).to_string();
        self.apply(m);
        Ok(san)
    }

    /// Plays a sequence such as `1. e4 e5 2. Nf3`. Move numbers are optional.
    /// If any move is wrong, the position is left unchanged.
    pub fn play_all(&mut self, text: &str) -> Result<(), MoveError> {
        let mut next = self.clone();
        for token in split_moves(text) {
            next.play(token)?;
        }
        *self = next;
        Ok(())
    }

    pub fn fen(&self) -> String {
        render_fen(&self.current)
    }

    pub fn turn(&self) -> Color {
        self.current.turn()
    }

    /// The number of the next move. It goes up after each move by Black.
    pub fn move_number(&self) -> u32 {
        self.current.fullmoves().get()
    }

    /// The position before the first move of the history.
    pub fn start(&self) -> Self {
        match &self.start_fen {
            Some(fen) => Self::from_fen(fen).expect("was validated when it was set"),
            None => Self::new(),
        }
    }

    /// The moves that led here, in SAN.
    pub fn history(&self) -> Vec<String> {
        let moves: Vec<String> = self.moves.iter().map(ToString::to_string).collect();
        self.start().uci_line_to_san(&moves)
    }

    /// The same board with the other side to move, as if the side to move had
    /// passed. `None` in check, where passing makes no sense. The history is
    /// dropped, since it contains no such move.
    pub fn passed(&self) -> Option<Self> {
        if self.current.is_check() {
            return None;
        }
        let current = self.current.clone().swap_turn().ok()?;
        Some(Self {
            start_fen: Some(render_fen(&current)),
            moves: Vec::new(),
            current,
        })
    }

    /// All pieces on the board, from a1 to h8.
    pub fn pieces(&self) -> Vec<PieceAt> {
        self.current
            .board()
            .iter()
            .map(|(square, piece)| PieceAt {
                side: piece.color,
                role: piece.role,
                square,
            })
            .collect()
    }

    /// All legal moves in SAN, sorted alphabetically.
    pub fn legal_moves(&self) -> Vec<String> {
        let mut moves: Vec<String> = self
            .current
            .legal_moves()
            .iter()
            .map(|m| SanPlus::from_move(self.current.clone(), *m).to_string())
            .collect();
        moves.sort();
        moves
    }

    /// All legal moves by square. A promotion is listed once, not once per piece.
    pub fn board_moves(&self) -> Vec<BoardMove> {
        let mut moves: Vec<BoardMove> = self
            .current
            .legal_moves()
            .iter()
            .filter_map(|m| match UciMove::from_standard(*m) {
                UciMove::Normal {
                    from,
                    to,
                    promotion,
                } => Some(BoardMove {
                    from,
                    to,
                    promotion: promotion.is_some(),
                }),
                _ => None,
            })
            .collect();
        moves.sort_by_key(|m| (m.from, m.to));
        moves.dedup();
        moves
    }

    pub fn legal_move_count(&self) -> usize {
        self.current.legal_moves().len()
    }

    pub fn is_check(&self) -> bool {
        self.current.is_check()
    }

    /// The squares of the last move in the history. For castling, those of the
    /// king.
    pub fn last_move(&self) -> Option<(Square, Square)> {
        match *self.moves.last()? {
            UciMove::Normal { from, to, .. } => Some((from, to)),
            _ => None,
        }
    }

    /// Set when the side to move has no legal move.
    pub fn game_over(&self) -> Option<GameOver> {
        if self.current.is_checkmate() {
            Some(GameOver::Checkmate)
        } else if self.current.is_stalemate() {
            Some(GameOver::Stalemate)
        } else {
            None
        }
    }

    /// The UCI `position` command for this position, including its history.
    ///
    /// Built only from validated data, never from raw user input.
    pub fn uci_command(&self) -> String {
        let mut command = match &self.start_fen {
            Some(fen) => format!("position fen {fen}"),
            None => "position startpos".to_owned(),
        };
        if !self.moves.is_empty() {
            command.push_str(" moves");
            for m in &self.moves {
                command.push(' ');
                m.append_to_string(&mut command);
            }
        }
        command
    }

    /// Converts a line of UCI moves to SAN. Stops at the first move that is not
    /// legal, so the result can be shorter than the input.
    pub fn uci_line_to_san<S: AsRef<str>>(&self, line: &[S]) -> Vec<String> {
        let mut position = self.current.clone();
        let mut sans = Vec::with_capacity(line.len());
        for text in line {
            let Some(m) = parse_uci(&position, text.as_ref()) else {
                break;
            };
            sans.push(SanPlus::from_move_and_play_unchecked(&mut position, m).to_string());
        }
        sans
    }

    /// Converts a line of SAN moves to UCI.
    pub fn san_line_to_uci<S: AsRef<str>>(&self, line: &[S]) -> Result<Vec<String>, MoveError> {
        let mut position = self.clone();
        for san in line {
            position.play(san.as_ref())?;
        }
        let new = &position.moves[self.moves.len()..];
        Ok(new.iter().map(ToString::to_string).collect())
    }

    /// Adds move numbers to a SAN line starting here: `12... Nf6 13. Bg5`.
    pub fn number_line<S: AsRef<str>>(&self, sans: &[S]) -> String {
        self.numbered_moves(sans).join(" ")
    }

    /// The same as [`Self::number_line`], move by move.
    pub fn numbered_moves<S: AsRef<str>>(&self, sans: &[S]) -> Vec<String> {
        let mut number = self.move_number();
        let mut turn = self.turn();
        let mut parts = Vec::with_capacity(sans.len());
        for (i, san) in sans.iter().enumerate() {
            let san = san.as_ref();
            parts.push(match turn {
                Color::White => format!("{number}. {san}"),
                Color::Black if i == 0 => format!("{number}... {san}"),
                Color::Black => san.to_owned(),
            });
            if turn == Color::Black {
                number += 1;
            }
            turn = !turn;
        }
        parts
    }

    pub(crate) fn chess(&self) -> &Chess {
        &self.current
    }

    fn parse_move(&self, input: &str) -> Result<Move, MoveError> {
        let text = input.trim().trim_end_matches(['!', '?']);
        let san = SanPlus::from_ascii(text.as_bytes())
            .ok()
            .map(|s| s.san)
            .filter(|san| *san != San::Null);

        if let Some(san) = san {
            match san.to_move(&self.current) {
                Ok(m) => return Ok(m),
                Err(shakmaty::san::SanError::AmbiguousSan) => {
                    return Err(MoveError::Ambiguous(text.to_owned()));
                }
                Err(_) => {}
            }
        }
        if let Some(m) = parse_uci(&self.current, text) {
            return Ok(m);
        }
        if san.is_some() || text.parse::<UciMove>().is_ok() {
            Err(MoveError::Illegal {
                input: text.to_owned(),
                legal: self.legal_moves(),
            })
        } else {
            Err(MoveError::Syntax(text.to_owned()))
        }
    }

    fn apply(&mut self, m: Move) {
        self.moves.push(UciMove::from_standard(m));
        self.current.play_unchecked(m);
    }
}

fn parse_uci(position: &Chess, text: &str) -> Option<Move> {
    match text.parse::<UciMove>().ok()? {
        UciMove::Null => None,
        uci => uci.to_move(position).ok(),
    }
}

fn render_fen(position: &Chess) -> String {
    Fen::from_position(position, EnPassantMode::Legal).to_string()
}

/// Splits text such as `1. e4 e5 2.Nf3` into moves, without checking them.
pub fn split_moves(text: &str) -> impl Iterator<Item = &str> {
    text.split_whitespace()
        .map(strip_move_number)
        .filter(|token| !token.is_empty())
}

/// `12.Nf3` -> `Nf3`, `12.` -> ``, `12...` -> ``, `...Nf6` -> `Nf6`.
fn strip_move_number(token: &str) -> &str {
    let rest = token.trim_start_matches(|c: char| c.is_ascii_digit());
    if rest.starts_with(['.', '…']) {
        rest.trim_start_matches(['.', '…'])
    } else {
        token
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn after(moves: &str) -> GamePosition {
        let mut p = GamePosition::new();
        p.play_all(moves).unwrap();
        p
    }

    #[test]
    fn accepts_san_uci_and_move_numbers() {
        let san = after("1. e4 e5 2.Nf3 Nc6");
        let uci = after("e2e4 e7e5 g1f3 b8c6");
        assert_eq!(san.fen(), uci.fen());
        assert_eq!(
            san.uci_command(),
            "position startpos moves e2e4 e7e5 g1f3 b8c6"
        );
    }

    #[test]
    fn castling_is_sent_in_standard_uci_form() {
        let p = after("e4 e5 Nf3 Nc6 Bc4 Bc5 O-O");
        assert!(p.uci_command().ends_with(" e1g1"));
    }

    #[test]
    fn fen_start_keeps_history() {
        let mut p = GamePosition::from_fen("4k3/8/8/8/8/8/4P3/4K3 w - - 0 1").unwrap();
        p.play("e4").unwrap();
        assert_eq!(
            p.uci_command(),
            "position fen 4k3/8/8/8/8/8/4P3/4K3 w - - 0 1 moves e2e4"
        );
    }

    #[test]
    fn rejects_bad_fens() {
        assert!(matches!(
            GamePosition::from_fen("hello"),
            Err(FenError::Syntax(_))
        ));
        // No kings.
        assert!(matches!(
            GamePosition::from_fen("8/8/8/8/8/8/8/8 w - - 0 1"),
            Err(FenError::IllegalPosition(_))
        ));
        // Side not to move is in check.
        assert!(matches!(
            GamePosition::from_fen("4k3/8/8/8/8/8/8/4RK2 w - - 0 1"),
            Err(FenError::IllegalPosition(_))
        ));
        // A FEN must not be able to smuggle in a second engine command.
        assert!(GamePosition::from_fen("4k3/8/8/8/8/8/8/4K3 w - - 0 1\nquit").is_err());
    }

    #[test]
    fn illegal_move_lists_alternatives() {
        let mut p = GamePosition::from_fen("k7/8/8/8/8/8/8/K7 w - - 0 1").unwrap();
        let Err(MoveError::Illegal { legal, .. }) = p.play("Kc3") else {
            panic!("expected an illegal move");
        };
        assert_eq!(legal, ["Ka2", "Kb1", "Kb2"]);
    }

    #[test]
    fn distinguishes_nonsense_ambiguous_and_null_moves() {
        let mut p = GamePosition::new();
        assert!(matches!(p.play("banana"), Err(MoveError::Syntax(_))));
        assert!(p.play("0000").is_err());
        assert!(p.play("--").is_err());

        let mut p = GamePosition::from_fen("4k3/8/8/8/8/8/4K3/R6R w - - 0 1").unwrap();
        assert!(matches!(p.play("Rd1"), Err(MoveError::Ambiguous(_))));
        p.play("Rad1").unwrap();
    }

    #[test]
    fn play_all_is_all_or_nothing() {
        let mut p = GamePosition::new();
        assert!(p.play_all("e4 e5 Ke3").is_err());
        assert_eq!(p.fen(), GamePosition::new().fen());
    }

    #[test]
    fn converts_and_numbers_lines() {
        let p = after("e4");
        let sans = p.uci_line_to_san(&["e7e5", "g1f3", "b8c6"]);
        assert_eq!(sans, ["e5", "Nf3", "Nc6"]);
        assert_eq!(p.number_line(&sans), "1... e5 2. Nf3 Nc6");
        assert_eq!(p.san_line_to_uci(&sans).unwrap(), ["e7e5", "g1f3", "b8c6"]);
        assert!(p.san_line_to_uci(&["e5", "e5"]).is_err());
    }

    #[test]
    fn line_conversion_stops_at_illegal_move() {
        let sans = GamePosition::new().uci_line_to_san(&["e2e4", "e2e4", "g1f3"]);
        assert_eq!(sans, ["e4"]);
    }

    #[test]
    fn play_returns_the_move_with_its_real_sign() {
        let mut p = after("f3 e5 g4");
        assert_eq!(p.play("d8h4").unwrap(), "Qh4#");
    }

    #[test]
    fn history_starts_from_the_first_position() {
        let p = after("1. e4 e5 2. Nf3");
        assert_eq!(p.history(), ["e4", "e5", "Nf3"]);
        assert_eq!(p.start().fen(), GamePosition::new().fen());

        let fen = "4k3/8/8/8/8/8/4P3/4K3 w - - 0 1";
        let mut p = GamePosition::from_fen(fen).unwrap();
        p.play("e4").unwrap();
        assert_eq!(p.history(), ["e4"]);
        assert_eq!(p.start().fen(), fen);
    }

    #[test]
    fn splits_moves_with_all_kinds_of_numbers() {
        let moves: Vec<&str> = split_moves("1. e4 e5 2.Nf3 2...Nc6 3… a6 ...Nf6 O-O").collect();
        assert_eq!(moves, ["e4", "e5", "Nf3", "Nc6", "a6", "Nf6", "O-O"]);
    }

    #[test]
    fn passing_changes_the_side_to_move_only() {
        let passed = after("e4 e5").passed().unwrap();
        assert_eq!(passed.turn(), Color::Black);
        assert_eq!(passed.pieces(), after("e4 e5").pieces());
        assert!(passed.uci_command().starts_with("position fen "));
        // Not possible in check.
        assert!(after("e4 f6 d4 g5 Qh5").passed().is_none());
        assert!(after("e4 e5 Nf3 f6 Bc4 d6 Bf7").passed().is_none());
    }

    #[test]
    fn knows_the_last_move() {
        assert_eq!(GamePosition::new().last_move(), None);
        let castled = after("e4 e5 Nf3 Nc6 Bc4 Bc5 O-O");
        assert_eq!(castled.last_move(), Some((Square::E1, Square::G1)));
    }

    #[test]
    fn lists_moves_for_a_board() {
        let moves = |fen: &str| {
            let p = GamePosition::from_fen(fen).unwrap();
            let moves = p.board_moves();
            for m in &moves {
                let piece = if m.promotion { "q" } else { "" };
                p.clone()
                    .play(&format!("{}{}{piece}", m.from, m.to))
                    .unwrap();
            }
            serde_json::to_value(moves).unwrap()
        };
        // Castling is a move of the king by two squares.
        let castling = moves("4k3/8/8/8/8/8/3PPP2/3QK2R w K - 0 1");
        let castling = castling.as_array().unwrap();
        let king = serde_json::json!({ "from": "e1", "to": "g1", "promotion": false });
        assert!(castling.contains(&king));
        assert!(
            !castling
                .iter()
                .any(|m| m["from"] == "e1" && m["to"] == "h1")
        );

        let promotion = moves("8/4P3/8/8/8/k7/8/K7 w - - 0 1");
        assert_eq!(
            promotion,
            serde_json::json!([
                { "from": "a1", "to": "b1", "promotion": false },
                { "from": "e7", "to": "e8", "promotion": true },
            ])
        );
        // En passant.
        let p = after("e4 a6 e5 d5");
        assert!(
            p.board_moves()
                .iter()
                .any(|m| (m.from, m.to) == (Square::E5, Square::D6))
        );
        assert!(after("f3 e5 g4 Qh4").board_moves().is_empty());
    }

    #[test]
    fn detects_game_over() {
        assert_eq!(after("f3 e5 g4 Qh4").game_over(), Some(GameOver::Checkmate));
        let stalemate = GamePosition::from_fen("k7/2Q5/1K6/8/8/8/8/8 b - - 0 1").unwrap();
        assert_eq!(stalemate.game_over(), Some(GameOver::Stalemate));
        assert_eq!(GamePosition::new().game_over(), None);
    }
}
