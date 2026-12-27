//! Puts engine results into words, so that the LLM need not interpret numbers.

use chess_core::{Color, GameOver, GamePosition};
use uci::{Analysis, AnalysisLine, Score};

/// Longer lines are cut; the later moves are guesswork anyway.
const SHOWN_MOVES: usize = 8;

/// `+0.80 (White is slightly better)`
pub fn evaluation(score: Score) -> String {
    let cp = match score {
        Score::Mate(n) => {
            let side = if n > 0 { "White" } else { "Black" };
            return format!("{side} mates in {}", n.unsigned_abs());
        }
        Score::Centipawns(cp) => cp,
    };
    let side = if cp > 0 { "White" } else { "Black" };
    let verdict = match cp.unsigned_abs() {
        0..=30 => "about equal".to_owned(),
        31..=90 => format!("{side} is slightly better"),
        91..=200 => format!("{side} is clearly better"),
        _ => format!("{side} is winning"),
    };
    format!("{score} ({verdict})")
}

/// `+0.35 (White is slightly better): 3... a6 4. Ba4`
pub fn line(position: &GamePosition, line: &AnalysisLine) -> String {
    let shown = &line.san[..line.san.len().min(SHOWN_MOVES)];
    format!(
        "{}: {}",
        evaluation(line.score),
        position.number_line(shown)
    )
}

pub fn analysis(position: &GamePosition, analysis: &Analysis) -> String {
    let mut out = format!(
        "{} to move. Evaluation: {}, depth {}.\n",
        side(position.turn()),
        evaluation(analysis.lines[0].score),
        analysis.depth
    );
    if let Some(wdl) = analysis.lines[0].wdl {
        out.push_str(&format!(
            "Expected results between equal engines: White wins {}%, draw {}%, Black wins {}%.\n",
            percent(wdl.win),
            percent(wdl.draw),
            percent(wdl.loss)
        ));
    }
    out.push_str("Best lines:\n");
    for (i, l) in analysis.lines.iter().enumerate() {
        out.push_str(&format!("{}. {}\n", i + 1, line(position, l)));
    }
    out
}

/// How a move compares with the best one, seen by the side that plays it.
pub fn comparison(mover: Color, best: &AnalysisLine, after: Score) -> Option<String> {
    let (Score::Centipawns(best_cp), Score::Centipawns(cp)) = (best.score, after) else {
        return None;
    };
    // Saturating, because a broken engine may report any number.
    let loss = mover.fold_wb(best_cp.saturating_sub(cp), cp.saturating_sub(best_cp));
    Some(match loss {
        ..=20 => "About as good as the engine's best move.".to_owned(),
        _ => format!(
            "About {:.1} pawns worse for {} than the engine's best move, {}.",
            f64::from(loss) / 100.0,
            side(mover),
            best.san[0]
        ),
    })
}

pub fn game_over(position: &GamePosition) -> Option<String> {
    position.game_over().map(|over| match over {
        GameOver::Checkmate => format!("{} is checkmated.", side(position.turn())),
        GameOver::Stalemate => "Stalemate: the game is drawn.".to_owned(),
    })
}

pub fn side(color: Color) -> &'static str {
    color.fold_wb("White", "Black")
}

fn percent(permille: u32) -> u32 {
    permille.saturating_add(5) / 10
}

#[cfg(test)]
mod tests {
    use super::*;

    fn best(cp: i32) -> AnalysisLine {
        AnalysisLine {
            depth: 1,
            score: Score::Centipawns(cp),
            wdl: None,
            san: vec!["d4".into()],
            uci: vec!["d2d4".into()],
        }
    }

    #[test]
    fn evaluations_name_the_right_side() {
        let cp = |n| evaluation(Score::Centipawns(n));
        assert_eq!(cp(-20), "-0.20 (about equal)");
        assert_eq!(cp(60), "+0.60 (White is slightly better)");
        assert_eq!(cp(-150), "-1.50 (Black is clearly better)");
        assert_eq!(cp(900), "+9.00 (White is winning)");
        assert_eq!(evaluation(Score::Mate(3)), "White mates in 3");
        assert_eq!(evaluation(Score::Mate(-1)), "Black mates in 1");
    }

    #[test]
    fn comparison_is_from_the_movers_side() {
        let text = |c, b, a| comparison(c, &best(b), Score::Centipawns(a)).unwrap();
        assert!(text(Color::White, 30, -170).starts_with("About 2.0 pawns worse for White"));
        assert!(text(Color::Black, -170, 30).starts_with("About 2.0 pawns worse for Black"));
        assert!(text(Color::White, 30, 25).starts_with("About as good"));
        // Slightly better than best only means the searches differ a little.
        assert!(text(Color::Black, 30, 10).starts_with("About as good"));
        assert_eq!(comparison(Color::White, &best(0), Score::Mate(2)), None);
    }

    #[test]
    fn absurd_engine_numbers_do_no_harm() {
        let text = |c, b, a| comparison(c, &best(b), Score::Centipawns(a)).unwrap();
        assert!(text(Color::White, i32::MAX, i32::MIN).contains("worse for White"));
        assert!(text(Color::Black, i32::MIN, i32::MAX).contains("worse for Black"));
        assert!(text(Color::Black, i32::MAX, i32::MIN).starts_with("About as good"));
        assert_eq!(percent(u32::MAX), u32::MAX / 10);
        assert_eq!((percent(964), percent(965)), (96, 97));
    }
}
