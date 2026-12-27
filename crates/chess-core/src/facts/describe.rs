//! Renders facts as plain sentences for the coach.

use shakmaty::{Color, Role};

use super::{Hanging, Phase, PieceAt, PieceCounts, Pin, PositionFacts, role_name};
use crate::GameOver;

impl PositionFacts {
    /// Short English sentences, most urgent first. Each one stands on its own.
    pub fn sentences(&self) -> Vec<String> {
        let mut out = Vec::new();
        let turn = side(self.side_to_move);
        out.push(match self.game_over {
            Some(GameOver::Checkmate) => {
                format!("{turn} is checkmated; the game is over.")
            }
            Some(GameOver::Stalemate) => {
                format!("{turn} has no legal move: stalemate, a draw.")
            }
            None => format!("{turn} is to move in the {}.", phase(self.phase)),
        });
        out.extend(self.tactics());
        self.material(&mut out);
        for color in [Color::White, Color::Black] {
            self.pawns(color, &mut out);
        }
        self.files(&mut out);
        if self.phase != Phase::Endgame {
            for color in [Color::White, Color::Black] {
                self.king(color, &mut out);
            }
        }
        out
    }

    /// Only checks, hanging pieces and pins.
    pub fn tactics(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.game_over.is_none() && !self.checkers.is_empty() {
            out.push(format!(
                "{} is in check from {}.",
                side(self.side_to_move),
                list(self.checkers.iter().map(piece))
            ));
        }
        out.extend(self.hanging.iter().map(|h| self.hanging(h)));
        out.extend(self.pins.iter().map(pin));
        out
    }

    fn hanging(&self, h: &Hanging) -> String {
        let owner = side(h.piece.side);
        let opponent = side(!h.piece.side);
        let state = if h.defended {
            "not defended well enough"
        } else {
            "undefended"
        };
        let who = if h.piece.side == self.side_to_move {
            format!("{opponent} threatens to win")
        } else {
            format!("{opponent}, to move, can win")
        };
        format!(
            "{owner}'s {} is {state}: {who} about {} by capturing with {}, counting only \
             captures on {}.",
            unowned(&h.piece),
            points(h.loss),
            piece(&h.attacker),
            h.piece.square,
        )
    }

    fn material(&self, out: &mut Vec<String>) {
        let m = &self.material;
        let extras = |own: &PieceCounts, other: &PieceCounts| {
            [
                (Role::Queen, own.queens, other.queens),
                (Role::Rook, own.rooks, other.rooks),
                (Role::Bishop, own.bishops, other.bishops),
                (Role::Knight, own.knights, other.knights),
                (Role::Pawn, own.pawns, other.pawns),
            ]
            .into_iter()
            .filter(|(_, a, b)| a > b)
            .map(|(role, a, b)| match a - b {
                1 => format!("1 {}", role_name(role)),
                n => format!("{n} {}s", role_name(role)),
            })
            .collect::<Vec<_>>()
        };
        let white = extras(&m.white, &m.black);
        let black = extras(&m.black, &m.white);
        let mut parts = Vec::new();
        if !white.is_empty() {
            parts.push(format!("White has {} more", list(white)));
        }
        if !black.is_empty() {
            parts.push(format!("Black has {} more", list(black)));
        }
        let total = match m.balance {
            0 => "material is level by piece value".to_owned(),
            n if n > 0 => format!("White is ahead by {} by piece value", points(n)),
            n => format!("Black is ahead by {} by piece value", points(-n)),
        };
        if parts.is_empty() {
            out.push("Material is equal.".to_owned());
        } else {
            out.push(format!("{}; {total}.", parts.join(", ")));
        }
        match (m.white.bishop_pair, m.black.bishop_pair) {
            (true, false) => out.push("Only White has the bishop pair.".to_owned()),
            (false, true) => out.push("Only Black has the bishop pair.".to_owned()),
            _ => {}
        }
    }

    fn pawns(&self, color: Color, out: &mut Vec<String>) {
        let owner = side(color);
        let p = self.pawns.get(color);
        for (name, squares) in [("a passed", &p.passed), ("an isolated", &p.isolated)] {
            match squares.as_slice() {
                [] => {}
                [square] => out.push(format!("{owner} has {name} pawn on {square}.")),
                _ => {
                    let name = name.split_once(' ').map_or(name, |(_, n)| n);
                    out.push(format!("{owner} has {name} pawns on {}.", list(squares)));
                }
            }
        }
        if !p.doubled_files.is_empty() {
            out.push(format!(
                "{owner} has doubled pawns on the {}.",
                file_list(&p.doubled_files)
            ));
        }
    }

    fn files(&self, out: &mut Vec<String>) {
        if self.open_files.len() == 8 {
            out.push("There are no pawns left.".to_owned());
            return;
        }
        if !self.open_files.is_empty() {
            let verb = if self.open_files.len() == 1 {
                "is"
            } else {
                "are"
            };
            out.push(format!(
                "The {} {verb} open (no pawns).",
                file_list(&self.open_files)
            ));
        }
        for color in [Color::White, Color::Black] {
            let half_open = &self.pawns.get(color).half_open_files;
            if !half_open.is_empty() {
                out.push(format!(
                    "{} has no pawn on the {}, where {} does (half-open).",
                    side(color),
                    file_list(half_open),
                    side(!color)
                ));
            }
        }
    }

    fn king(&self, color: Color, out: &mut Vec<String>) {
        let owner = side(color);
        let k = self.kings.get(color);
        let castling = match (k.may_castle_kingside, k.may_castle_queenside) {
            (true, true) => "still has the right to castle on both sides",
            (true, false) => "still has the right to castle kingside only",
            (false, true) => "still has the right to castle queenside only",
            (false, false) => "can no longer castle or has already done so",
        };
        let shield = if k.shield.is_empty() {
            "no pawns close in front of it".to_owned()
        } else {
            format!("pawn cover on {}", list(&k.shield))
        };
        let mut text = format!(
            "{owner}'s king on {} has {shield}; {owner} {castling}.",
            k.square
        );
        if !k.files_without_pawn.is_empty() {
            text.push_str(&format!(
                " {owner} has no pawn on the {} near the king.",
                file_list(&k.files_without_pawn)
            ));
        }
        out.push(text);
        if !k.attackers.is_empty() {
            out.push(format!(
                "Squares around {owner}'s king are attacked by {}.",
                list(k.attackers.iter().map(piece))
            ));
        }
    }
}

fn pin(p: &Pin) -> String {
    let target = &p.shielded;
    let consequence = if target.role == Role::King {
        "it may not leave that line"
    } else {
        "moving it off that line exposes the piece behind"
    };
    format!(
        "{} is pinned to the {} by {}; {consequence}.",
        piece(&p.pinned),
        unowned(target),
        piece(&p.pinned_by),
    )
}

fn side(color: Color) -> &'static str {
    color.fold_wb("White", "Black")
}

fn phase(phase: Phase) -> &'static str {
    match phase {
        Phase::Opening => "opening",
        Phase::Middlegame => "middlegame",
        Phase::Endgame => "endgame",
    }
}

fn piece(p: &PieceAt) -> String {
    format!("{}'s {}", side(p.side), unowned(p))
}

fn unowned(p: &PieceAt) -> String {
    format!("{} on {}", role_name(p.role), p.square)
}

fn points(n: i32) -> String {
    match n {
        1 => "1 point".to_owned(),
        n => format!("{n} points"),
    }
}

fn file_list(files: &[char]) -> String {
    let s = if files.len() == 1 { "" } else { "s" };
    format!("{}-file{s}", list(files))
}

/// `a`, `a and b`, `a, b and c`
fn list<T: ToString>(items: impl IntoIterator<Item = T>) -> String {
    let mut items: Vec<String> = items.into_iter().map(|i| i.to_string()).collect();
    match items.pop() {
        None => String::new(),
        Some(last) if items.is_empty() => last,
        Some(last) => format!("{} and {last}", items.join(", ")),
    }
}
