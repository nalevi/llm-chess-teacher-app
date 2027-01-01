use std::fmt;

use chess_core::Color;
use serde::Serialize;

/// An engine evaluation.
///
/// UCI reports scores from the side to move. `Score::for_white` converts
/// them once, when results are assembled; public results are always from
/// White's point of view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Score {
    /// Hundredths of a pawn.
    Centipawns(i32),
    /// Moves until mate. Negative means the point-of-view side gets mated.
    Mate(i32),
}

impl Score {
    pub(crate) fn for_white(self, side_to_move: Color) -> Self {
        match (side_to_move, self) {
            (Color::White, score) => score,
            (Color::Black, Score::Centipawns(cp)) => Score::Centipawns(cp.saturating_neg()),
            (Color::Black, Score::Mate(n)) => Score::Mate(n.saturating_neg()),
        }
    }
}

impl Score {
    /// How much of an evaluation bar belongs to White, from 0 to 1, for a score
    /// from White's point of view. Differences matter most near equality. The
    /// constant is the one Lichess found by comparing scores with results.
    pub fn white_share(self) -> f64 {
        match self {
            Score::Centipawns(cp) => 1.0 / (1.0 + (-0.003_682_08 * f64::from(cp)).exp()),
            Score::Mate(n) if n > 0 => 1.0,
            Score::Mate(_) => 0.0,
        }
    }
}

impl fmt::Display for Score {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Score::Centipawns(0) => f.write_str("0.00"),
            Score::Centipawns(cp) => write!(f, "{:+.2}", f64::from(cp) / 100.0),
            Score::Mate(n) => write!(f, "#{n}"),
        }
    }
}

/// Expected result in permille: win, draw, loss.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Wdl {
    pub win: u32,
    pub draw: u32,
    pub loss: u32,
}

impl Wdl {
    pub(crate) fn for_white(self, side_to_move: Color) -> Self {
        match side_to_move {
            Color::White => self,
            Color::Black => Wdl {
                win: self.loss,
                draw: self.draw,
                loss: self.win,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn black_scores_are_flipped() {
        let flip = |s: Score| s.for_white(Color::Black);
        assert_eq!(flip(Score::Centipawns(35)), Score::Centipawns(-35));
        assert_eq!(flip(Score::Mate(-2)), Score::Mate(2));
        assert_eq!(Score::Mate(3).for_white(Color::White), Score::Mate(3));
    }

    #[test]
    fn evaluation_bar() {
        let share = |s: Score| s.white_share();
        assert!((share(Score::Centipawns(0)) - 0.5).abs() < 1e-9);
        assert!(share(Score::Centipawns(100)) > 0.55);
        let both = share(Score::Centipawns(250)) + share(Score::Centipawns(-250));
        assert!((both - 1.0).abs() < 1e-9);
        assert!(share(Score::Mate(5)) > share(Score::Centipawns(900)));
        assert!(share(Score::Mate(-5)) < share(Score::Centipawns(-900)));
    }

    #[test]
    fn display() {
        assert_eq!(Score::Centipawns(35).to_string(), "+0.35");
        assert_eq!(Score::Centipawns(-120).to_string(), "-1.20");
        assert_eq!(Score::Centipawns(0).to_string(), "0.00");
        assert_eq!(Score::Mate(-2).to_string(), "#-2");
    }
}
