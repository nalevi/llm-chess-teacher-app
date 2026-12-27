//! Finds the lines an answer quotes and checks that they can be played.
//!
//! The coach is told to write lines as `[[Nxe5 Nxe5 d4]]`, starting from the
//! position the question is about.

use chess_core::{GamePosition, split_moves};

const OPEN: &str = "[[";
const CLOSE: &str = "]]";
/// Anything longer, brackets included, is text. Otherwise an opening without an
/// end would hold back the rest of the answer.
const LONGEST_LINE: usize = 1000;

/// A piece of an answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    Text(String),
    Line(QuotedLine),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuotedLine {
    /// What stood between the brackets.
    pub quoted: String,
    /// The moves in SAN, up to the first problem.
    pub moves: Vec<String>,
    /// `None` if the whole line is fine. This says nothing about whether the
    /// moves are good.
    pub problem: Option<Problem>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// There were no moves between the brackets.
    Empty,
    /// This cannot be played, or is not a move at all.
    NotPlayable(String),
    /// The move is legal but is not the check or mate it is said to be.
    WrongSign(String),
}

/// Splits an answer into text and lines, and replays each line from `position`.
pub fn check_lines(position: &GamePosition, answer: &str) -> Vec<Part> {
    let (mut parts, rest) = complete_parts(position, answer);
    if !rest.is_empty() {
        parts.push(Part::Text(rest.to_owned()));
    }
    parts
}

/// Does the same as [`check_lines`] while the answer is still arriving. Text is
/// passed on at once, lines as soon as they are complete.
#[derive(Debug)]
pub struct LineChecker {
    position: GamePosition,
    /// What may be the beginning of a line.
    pending: String,
}

impl LineChecker {
    pub fn new(position: GamePosition) -> Self {
        Self {
            position,
            pending: String::new(),
        }
    }

    pub fn push(&mut self, text: &str) -> Vec<Part> {
        self.pending.push_str(text);
        let (mut parts, rest) = complete_parts(&self.position, &self.pending);
        let keep = match rest.rfind(OPEN) {
            Some(open) if rest.len() - open <= LONGEST_LINE => open,
            // The second bracket may be on its way.
            _ if rest.ends_with('[') => rest.len() - 1,
            _ => rest.len(),
        };
        let (text, pending) = rest.split_at(keep);
        if !text.is_empty() {
            parts.push(Part::Text(text.to_owned()));
        }
        self.pending = pending.to_owned();
        parts
    }

    /// Returns what was held back, once the answer is complete.
    pub fn finish(&mut self) -> Vec<Part> {
        match std::mem::take(&mut self.pending) {
            rest if rest.is_empty() => Vec::new(),
            rest => vec![Part::Text(rest)],
        }
    }
}

/// Everything up to the last complete line, and the rest.
fn complete_parts<'a>(position: &GamePosition, answer: &'a str) -> (Vec<Part>, &'a str) {
    let mut parts = Vec::new();
    let mut rest = answer;
    while let Some((before, quoted, after)) = next_line(rest) {
        if !before.is_empty() {
            parts.push(Part::Text(before.to_owned()));
        }
        parts.push(Part::Line(check(position, quoted)));
        rest = after;
    }
    (parts, rest)
}

/// Text before the next line, the line, and the text after it.
fn next_line(text: &str) -> Option<(&str, &str, &str)> {
    // A loop, not recursion: an answer may contain any number of stray brackets.
    let mut from = 0;
    while let Some(found) = text[from..].find(CLOSE) {
        let close = from + found;
        // The last opening before it, so that a stray one does not swallow text.
        if let Some(found) = text[from..close].rfind(OPEN)
            && close + CLOSE.len() - (from + found) <= LONGEST_LINE
        {
            let open = from + found;
            return Some((
                &text[..open],
                &text[open + OPEN.len()..close],
                &text[close + CLOSE.len()..],
            ));
        }
        from = close + CLOSE.len();
    }
    None
}

fn check(position: &GamePosition, quoted: &str) -> QuotedLine {
    let mut position = position.clone();
    let mut moves = Vec::new();
    let mut problem = None;
    for token in split_moves(quoted) {
        let Ok(san) = position.play(token) else {
            problem = Some(Problem::NotPlayable(token.to_owned()));
            break;
        };
        let sign = claimed_sign(token);
        if (sign == Some('#') && !san.ends_with('#'))
            || (sign == Some('+') && !san.ends_with(['+', '#']))
        {
            problem = Some(Problem::WrongSign(token.to_owned()));
            break;
        }
        moves.push(san);
    }
    if moves.is_empty() && problem.is_none() {
        problem = Some(Problem::Empty);
    }
    QuotedLine {
        quoted: quoted.to_owned(),
        moves,
        problem,
    }
}

fn claimed_sign(token: &str) -> Option<char> {
    token
        .trim_end_matches(['!', '?'])
        .chars()
        .last()
        .filter(|c| matches!(c, '+' | '#'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(s: &str) -> Part {
        Part::Text(s.to_owned())
    }

    fn line(quoted: &str, moves: &[&str], problem: Option<Problem>) -> Part {
        Part::Line(QuotedLine {
            quoted: quoted.to_owned(),
            moves: moves.iter().map(|m| (*m).to_owned()).collect(),
            problem,
        })
    }

    fn after(moves: &str) -> GamePosition {
        let mut p = GamePosition::new();
        p.play_all(moves).unwrap();
        p
    }

    #[test]
    fn separates_lines_from_text() {
        let parts = check_lines(&GamePosition::new(), "Try [[e4 e5 Nf3]], or [[1. d4 d5]].");
        assert_eq!(
            parts,
            [
                text("Try "),
                line("e4 e5 Nf3", &["e4", "e5", "Nf3"], None),
                text(", or "),
                line("1. d4 d5", &["d4", "d5"], None),
                text("."),
            ]
        );
    }

    #[test]
    fn every_line_starts_from_the_position_asked_about() {
        let parts = check_lines(&after("e4"), "[[1... e5 2. Nf3]] [[1... c5]] [[Nf3]]");
        assert_eq!(parts[0], line("1... e5 2. Nf3", &["e5", "Nf3"], None));
        assert_eq!(parts[2], line("1... c5", &["c5"], None));
        // It is Black's move.
        let problem = Some(Problem::NotPlayable("Nf3".into()));
        assert_eq!(parts[4], line("Nf3", &[], problem));
    }

    #[test]
    fn keeps_the_moves_before_an_illegal_one() {
        let parts = check_lines(&GamePosition::new(), "[[e4 e5 Ke3 Nc6]]");
        let problem = Some(Problem::NotPlayable("Ke3".into()));
        assert_eq!(parts, [line("e4 e5 Ke3 Nc6", &["e4", "e5"], problem)]);
    }

    #[test]
    fn notices_a_capture_that_takes_nothing() {
        let parts = check_lines(&after("e4 e5 Nf3"), "[[Nxc6]]");
        let problem = Some(Problem::NotPlayable("Nxc6".into()));
        assert_eq!(parts, [line("Nxc6", &[], problem)]);
    }

    #[test]
    fn notices_a_wrong_mate_or_check() {
        let p = after("f3 e5 g4");
        assert_eq!(
            check_lines(&p, "[[Qh4#!]]"),
            [line("Qh4#!", &["Qh4#"], None)]
        );
        // Leaving out the sign is fine.
        assert_eq!(check_lines(&p, "[[Qh4]]"), [line("Qh4", &["Qh4#"], None)]);
        for quoted in ["Qf6#", "Qf6+"] {
            assert_eq!(
                check_lines(&p, &format!("[[{quoted}]]")),
                [line(quoted, &[], Some(Problem::WrongSign(quoted.into())))]
            );
        }
    }

    #[test]
    fn copes_with_odd_brackets() {
        let p = GamePosition::new();
        assert_eq!(check_lines(&p, ""), []);
        assert_eq!(check_lines(&p, "no lines"), [text("no lines")]);
        assert_eq!(check_lines(&p, "[[e4"), [text("[[e4")]);
        assert_eq!(
            check_lines(&p, "a ]] b [[e4]]"),
            [text("a ]] b "), line("e4", &["e4"], None)]
        );
        assert_eq!(
            check_lines(&p, "[[ oops [[e4]]"),
            [text("[[ oops "), line("e4", &["e4"], None)]
        );
        assert_eq!(
            check_lines(&p, "[[ ]]"),
            [line(" ", &[], Some(Problem::Empty))]
        );
    }

    #[test]
    fn survives_any_number_of_stray_brackets() {
        let p = GamePosition::new();
        let stray = "]]".repeat(100_000);
        let parts = check_lines(&p, &format!("{stray}[[e4]]"));
        assert_eq!(parts, [text(&stray), line("e4", &["e4"], None)]);
        assert_eq!(check_lines(&p, &stray), [text(&stray)]);
        let stray = "[[".repeat(100_000);
        assert_eq!(check_lines(&p, &stray), [text(&stray)]);
    }

    #[test]
    fn checks_lines_while_they_arrive() {
        let p = after("e4");
        let merged = |parts: Vec<Part>| {
            let mut out: Vec<Part> = Vec::new();
            for part in parts {
                match (out.last_mut(), part) {
                    (Some(Part::Text(before)), Part::Text(next)) => before.push_str(&next),
                    (_, part) => out.push(part),
                }
            }
            out
        };
        for answer in [
            "Play [[e5 Nf3]], not [[Ke7]] – or [[c5]]",
            "a [b] ]] [[[e5]] [[ x [[c5]] é [[e5",
            "[[e5]][[c5]]",
            "ends with [",
        ] {
            let chars: Vec<char> = answer.chars().collect();
            for size in 1..=chars.len() {
                let mut checker = LineChecker::new(p.clone());
                let mut parts = Vec::new();
                for chunk in chars.chunks(size) {
                    parts.extend(checker.push(&chunk.iter().collect::<String>()));
                }
                parts.extend(checker.finish());
                assert_eq!(merged(parts), check_lines(&p, answer), "{answer} by {size}");
            }
        }
    }

    #[test]
    fn the_length_limit_is_the_same_while_arriving() {
        let p = GamePosition::new();
        for (length, is_line) in [(LONGEST_LINE, true), (LONGEST_LINE + 1, false)] {
            let answer = format!("[[{}]]", "x".repeat(length - 4));
            let whole = check_lines(&p, &answer);
            assert_eq!(matches!(whole[..], [Part::Line(_)]), is_line);
            for size in [1, 7, 100, length] {
                let mut checker = LineChecker::new(p.clone());
                let mut parts = Vec::new();
                for chunk in answer.as_bytes().chunks(size) {
                    parts.extend(checker.push(std::str::from_utf8(chunk).unwrap()));
                }
                parts.extend(checker.finish());
                let has_line = parts.iter().any(|p| matches!(p, Part::Line(_)));
                assert_eq!(has_line, is_line, "{length} by {size}");
            }
        }
    }

    #[test]
    fn text_is_not_held_back_without_need() {
        let mut checker = LineChecker::new(GamePosition::new());
        assert_eq!(checker.push("Best is "), [text("Best is ")]);
        assert_eq!(checker.push("now [[e4"), [text("now ")]);
        assert_eq!(checker.push(" e5]"), []);
        assert_eq!(
            checker.push("]."),
            [line("e4 e5", &["e4", "e5"], None), text(".")]
        );
        // An opening that is never closed does not block the rest for ever.
        let long = format!("[[{}", "x".repeat(LONGEST_LINE));
        assert_eq!(checker.push(&long), [text(&long)]);
    }

    #[test]
    fn copes_with_other_scripts() {
        let parts = check_lines(&GamePosition::new(), "Lépj: [[e4 é5]] – jó");
        let problem = Some(Problem::NotPlayable("é5".into()));
        assert_eq!(
            parts,
            [
                text("Lépj: "),
                line("e4 é5", &["e4"], problem),
                text(" – jó")
            ]
        );
    }
}
