//! Parsing of engine output. Unknown or malformed parts are ignored, as the UCI
//! specification asks.

use crate::score::{Score, Wdl};

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Message {
    IdName(String),
    IdAuthor(String),
    Option(EngineOption),
    UciOk,
    ReadyOk,
    Info(Info),
    /// Free text from the engine, including error reports.
    InfoString(String),
    BestMove,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EngineOption {
    pub name: String,
    /// `min` and `max` of a numeric option.
    pub range: Option<(i64, i64)>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Info {
    pub depth: Option<u32>,
    pub seldepth: Option<u32>,
    pub multipv: Option<u32>,
    pub score: Option<Score>,
    /// The score is only a lower or upper bound, not a real evaluation.
    pub is_bound: bool,
    pub wdl: Option<Wdl>,
    pub nodes: Option<u64>,
    pub nps: Option<u64>,
    pub time_ms: Option<u64>,
    pub pv: Vec<String>,
}

pub(crate) fn parse(line: &str) -> Message {
    let line = line.trim();
    let (keyword, rest) = split_word(line);
    match keyword {
        "id" => match split_word(rest) {
            ("name", name) => Message::IdName(name.to_owned()),
            ("author", author) => Message::IdAuthor(author.to_owned()),
            _ => Message::Other,
        },
        "option" => parse_option(rest).map_or(Message::Other, Message::Option),
        "uciok" => Message::UciOk,
        "readyok" => Message::ReadyOk,
        "bestmove" => Message::BestMove,
        "info" => match split_word(rest) {
            ("string", text) => Message::InfoString(text.to_owned()),
            _ => Message::Info(parse_info(rest)),
        },
        _ => Message::Other,
    }
}

fn split_word(text: &str) -> (&str, &str) {
    match text.split_once(char::is_whitespace) {
        Some((word, rest)) => (word, rest.trim_start()),
        None => (text, ""),
    }
}

/// `name Skill Level type spin default 20 min 0 max 20`. Names contain spaces.
fn parse_option(text: &str) -> Option<EngineOption> {
    let (name, rest) = text.strip_prefix("name ")?.split_once(" type ")?;
    let words: Vec<&str> = rest.split_whitespace().collect();
    let number_after = |key: &str| {
        let i = words.iter().position(|w| *w == key)?;
        words.get(i + 1)?.parse::<i64>().ok()
    };
    let range = (words.first() == Some(&"spin"))
        .then(|| Some((number_after("min")?, number_after("max")?)))
        .flatten();
    Some(EngineOption {
        name: name.trim().to_owned(),
        range,
    })
}

fn parse_info(text: &str) -> Info {
    let mut info = Info::default();
    let mut words = text.split_whitespace();
    while let Some(word) = words.next() {
        match word {
            "depth" => info.depth = next_number(&mut words),
            "seldepth" => info.seldepth = next_number(&mut words),
            "multipv" => info.multipv = next_number(&mut words),
            "nodes" => info.nodes = next_number(&mut words),
            "nps" => info.nps = next_number(&mut words),
            "time" => info.time_ms = next_number(&mut words),
            "cp" => info.score = next_number(&mut words).map(Score::Centipawns),
            "mate" => info.score = next_number(&mut words).map(Score::Mate),
            "lowerbound" | "upperbound" => info.is_bound = true,
            "wdl" => {
                if let (Some(win), Some(draw), Some(loss)) = (
                    next_number(&mut words),
                    next_number(&mut words),
                    next_number(&mut words),
                ) {
                    info.wdl = Some(Wdl { win, draw, loss });
                }
            }
            // Both run to the end of the line.
            "pv" => info.pv = words.by_ref().map(str::to_owned).collect(),
            "string" => break,
            _ => {}
        }
    }
    info
}

fn next_number<'a, T: std::str::FromStr>(words: &mut impl Iterator<Item = &'a str>) -> Option<T> {
    words.next()?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a_full_info_line() {
        let Message::Info(info) = parse(
            "info depth 20 seldepth 28 multipv 2 score cp -31 wdl 40 880 80 nodes 1234567 \
             nps 1000000 hashfull 500 tbhits 0 time 1234 pv e7e5 g1f3",
        ) else {
            panic!("not an info line");
        };
        assert_eq!(info.depth, Some(20));
        assert_eq!(info.multipv, Some(2));
        assert_eq!(info.score, Some(Score::Centipawns(-31)));
        assert_eq!(
            info.wdl,
            Some(Wdl {
                win: 40,
                draw: 880,
                loss: 80
            })
        );
        assert_eq!(info.nodes, Some(1_234_567));
        assert_eq!(info.pv, ["e7e5", "g1f3"]);
        assert!(!info.is_bound);
    }

    #[test]
    fn marks_bounds_and_mates() {
        let Message::Info(info) = parse("info depth 9 score mate -3 upperbound pv a2a3") else {
            panic!("not an info line");
        };
        assert_eq!(info.score, Some(Score::Mate(-3)));
        assert!(info.is_bound);
    }

    #[test]
    fn parses_options_with_spaces_in_the_name() {
        assert_eq!(
            parse("option name Skill Level type spin default 20 min 0 max 20"),
            Message::Option(EngineOption {
                name: "Skill Level".into(),
                range: Some((0, 20))
            })
        );
        assert_eq!(
            parse("option name Clear Hash type button"),
            Message::Option(EngineOption {
                name: "Clear Hash".into(),
                range: None
            })
        );
    }

    #[test]
    fn tolerates_garbage() {
        assert_eq!(parse(""), Message::Other);
        assert_eq!(parse("Stockfish 19 by the developers"), Message::Other);
        assert_eq!(parse("option name broken"), Message::Other);
        assert_eq!(
            parse("info depth banana score cp"),
            Message::Info(Info::default())
        );
        assert_eq!(
            parse("info string CRITICAL ERROR"),
            Message::InfoString("CRITICAL ERROR".into())
        );
    }
}
