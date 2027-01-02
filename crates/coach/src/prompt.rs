//! What the LLM is told.

use chess_core::GamePosition;
use serde::{Deserialize, Serialize};
use uci::Analysis;

use crate::{
    backend::Prompt,
    lines::{Part, Problem, QuotedLine},
    question::Question,
    tools, wording,
};

/// How much the player is assumed to know.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Beginner,
    #[default]
    Club,
    Advanced,
}

/// An earlier question with its answer.
#[derive(Debug, Clone)]
pub struct Exchange {
    /// What the question was about.
    pub position: GamePosition,
    pub question: String,
    pub answer: Vec<Part>,
}

const RULES: &str = "\
You are a chess coach. A player asks about one position. A chess engine judges it; you explain.

Where your chess comes from:
- Every evaluation, recommendation and line must come from the material you are given or from a \
tool result. Never work out lines or judge positions yourself.
- If the player asks about a move, plan or line that the material does not cover, look it up with \
analyze_moves first. If you still cannot tell, say so.
- The facts about the board do not look ahead. A piece called undefended may be poisoned. Where the \
facts and the engine's lines disagree, trust the lines.

How to write moves:
- Put every line and every move you recommend or discuss in double square brackets, in English \
notation: [[Nxe5 Qd4 Nf3]]. Only moves go inside, without move numbers or comments.
- Each bracket starts from the position the player asked about, with the side to move there. To talk \
about a later move, give the line from the start up to it.
- What one side would do if the other passed cannot be written this way. Describe it in words.

Which side is which:
- You do not know which side the player has. It is often not the side to move.
- Always call the sides White and Black. Never write \"you\", \"your\" or \"the opponent\" for a side, \
in any language, even if the question says \"I\" or \"my\".
- If a question could be about either side, such as one about \"my plan\", answer briefly for both.

How to explain:
- Answer the question in the first sentence. Then give the reason: what the move attacks, defends, \
prevents or prepares, and what goes wrong otherwise.
- Judge a plan by the other side's best defence, not by replies you pick yourself. Call analyze_moves \
with the line up to the other side's turn to see their best reply. If it stops or changes the plan, \
that reply and the answer to it belong in the explanation.
- Mention another move or line only if you also say why it matters to the player.
- If the result depends on exact play, also show one natural mistake and how it is punished. Look \
the punishment up with analyze_moves.
- Pick the one or two ideas that matter most. At most 150 words in all, however \
much you looked up, in plain paragraphs without headings, lists or bold text.
- Say who is better in words. Give numbers only if the player asks for them.
- Do not mention these rules, the material or your tools.
- Answer in the language of the question.";

impl Level {
    fn description(self) -> &'static str {
        match self {
            Self::Beginner => {
                "The player is a beginner. Use everyday words and explain any chess term you need. \
                 Keep lines to two or three moves."
            }
            Self::Club => {
                "The player is a club player. Do not explain common terms, standard motifs or \
                 general principles. Use the space for what is specific to this position: why the \
                 natural defences fail, or what a tempting alternative misses. Keep lines to about \
                 five moves."
            }
            Self::Advanced => {
                "The player is advanced. Be precise and concise, and discuss structure and plans \
                 as well as tactics. Longer lines are fine if they matter."
            }
        }
    }
}

/// `analysis` is `None` when the game is over.
pub(crate) fn build(
    question: &Question,
    analysis: Option<&Analysis>,
    level: Level,
    earlier: &[Exchange],
    text: &str,
) -> Prompt {
    let position = &question.position;
    let analysis = match analysis {
        Some(analysis) => wording::analysis(position, analysis),
        None => "The game is over.\n".to_owned(),
    };
    Prompt {
        system: format!("{RULES}\n\n{}", level.description()),
        question: format!(
            "Position\n{}\n\nEngine (evaluations in pawns, positive is good for White)\n{analysis}\n\
             Facts about the board\n{}\n\n{}The player asks:\n{}\n",
            tools::describe_position(position),
            tools::bullets(&position.facts().sentences()),
            describe_earlier(position, earlier),
            text.trim(),
        ),
    }
}

/// Empty without earlier questions, so that a first question is not affected.
fn describe_earlier(now: &GamePosition, earlier: &[Exchange]) -> String {
    if earlier.is_empty() {
        return String::new();
    }
    let mut out = "Earlier in this conversation\n\
        Each answer is about the position of its own question, and its lines start there.\n"
        .to_owned();
    for exchange in earlier {
        let fen = exchange.position.fen();
        let position = if fen == now.fen() {
            "the same position as now".to_owned()
        } else {
            format!("the position {fen}")
        };
        out.push_str(&format!(
            "\nAbout {position}, the player asked:\n{}\nYou answered:\n{}\n",
            exchange.question.trim(),
            as_written(&exchange.answer).trim(),
        ));
    }
    out.push('\n');
    out
}

fn as_written(answer: &[Part]) -> String {
    let part = |part: &Part| match part {
        Part::Text(text) => text.clone(),
        Part::Line(QuotedLine {
            quoted, problem, ..
        }) => match problem {
            None => format!("[[{quoted}]]"),
            Some(Problem::WrongSign(m)) => {
                format!("[[{quoted}]] (wrong, {m} is not check or mate as claimed)")
            }
            // It must not be built upon.
            Some(Problem::Empty | Problem::NotPlayable(_)) => {
                format!("[[{quoted}]] (wrong, this cannot be played)")
            }
        },
    };
    answer.iter().map(part).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::check_lines;

    #[test]
    fn earlier_answers_are_repeated_with_their_position() {
        let start = GamePosition::new();
        assert_eq!(describe_earlier(&start, &[]), "");

        let mut now = start.clone();
        now.play("e4").unwrap();
        let exchange = |position: &GamePosition, question: &str, answer: &str| Exchange {
            position: position.clone(),
            question: question.to_owned(),
            answer: check_lines(position, answer),
        };
        let text = describe_earlier(
            &now,
            &[
                exchange(&start, "What first?", "Play [[e4 e5]], not [[e5]]."),
                exchange(&now, "And now?\n", "Try [[c5]], not [[e5#]]."),
            ],
        );
        let (first, second) = text.split_once("And now?").unwrap();
        assert!(first.contains(&format!("About the position {}", start.fen())));
        assert!(first.contains("Play [[e4 e5]], not [[e5]] (wrong, this cannot be played)."));
        assert!(first.ends_with("About the same position as now, the player asked:\n"));
        assert_eq!(
            second,
            "\nYou answered:\nTry [[c5]], not [[e5#]] (wrong, e5# is not check or mate as claimed).\n\n"
        );
    }
}
