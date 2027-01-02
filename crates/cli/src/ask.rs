use std::{
    error::Error,
    io::{Write, stdout},
    path::PathBuf,
    sync::Arc,
};

use chess_core::GamePosition;
use clap::{Args, ValueEnum};
use coach::{ClaudeCode, Coach, CoachAnswer, CoachEvent, Level, Part, Problem, QuotedLine};
use serde_json::Value;
use uci::find_program;

use crate::{EngineArgs, PositionArgs};

#[derive(Args)]
pub struct AskArgs {
    /// For example "Why not take on e5?"
    question: String,
    #[command(flatten)]
    position: PositionArgs,
    /// How much chess the answer may assume.
    #[arg(long, value_enum, default_value_t = LevelArg::Club)]
    level: LevelArg,
    /// Claude model, for example "sonnet". Default: what your plan uses.
    #[arg(long)]
    model: Option<String>,
    /// Claude Code program. Default: the installed one.
    #[arg(long, env = "COACH_CLAUDE")]
    claude: Option<PathBuf>,
    #[command(flatten)]
    engine: EngineArgs,
}

#[derive(Clone, Copy, ValueEnum)]
enum LevelArg {
    Beginner,
    Club,
    Advanced,
}

impl From<LevelArg> for Level {
    fn from(level: LevelArg) -> Self {
        match level {
            LevelArg::Beginner => Self::Beginner,
            LevelArg::Club => Self::Club,
            LevelArg::Advanced => Self::Advanced,
        }
    }
}

pub async fn ask(args: AskArgs) -> Result<(), Box<dyn Error>> {
    if args.question.trim().is_empty() {
        return Err("the question is empty".into());
    }
    let position = args.position.position()?;
    let program = args.claude.or_else(|| find_program("claude")).ok_or(
        "Claude Code not found. Install it (macOS: brew install --cask claude-code), run \
         `claude auth login`, or pass --claude <path>",
    )?;
    let mut backend = ClaudeCode::new(program);
    backend.model = args.model;

    let analyzer = args.engine.start().await?;
    let mut coach = Coach::new(Arc::new(backend), analyzer.clone()).await?;
    coach.level = args.level.into();
    let result = match coach.ask(position.clone(), &[], &args.question).await {
        Ok(answer) => print_answer(&position, answer).await,
        Err(error) => Err(error.into()),
    };
    analyzer.shutdown().await;
    result
}

async fn print_answer(
    position: &GamePosition,
    mut answer: CoachAnswer,
) -> Result<(), Box<dyn Error>> {
    let mut lines = 0;
    let mut unverified = 0;
    let mut tools = Vec::new();
    while let Some(event) = answer.next().await {
        match event {
            Ok(CoachEvent::Part(Part::Text(text))) => print!("{}", printable(&text)),
            Ok(CoachEvent::Part(Part::Line(line))) => {
                lines += 1;
                unverified += usize::from(line.problem.is_some());
                print!("{}", printable(&show_line(position, &line)));
            }
            Ok(CoachEvent::ToolCall { name, input }) => {
                tools.push(printable(&show_call(&name, &input)))
            }
            Err(error) => {
                println!();
                return Err(error.into());
            }
        }
        stdout().flush()?;
    }
    println!("\n");
    println!(
        "Lines: {lines} quoted, {} playable, {unverified} unverified",
        lines - unverified
    );
    let tools = if tools.is_empty() {
        "none needed".to_owned()
    } else {
        tools.join(", ")
    };
    println!("Looked up: {tools}");
    Ok(())
}

/// Control characters could change the terminal, and the text is not ours.
fn printable(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect()
}

fn show_line(position: &GamePosition, line: &QuotedLine) -> String {
    let problem = match &line.problem {
        None => return position.number_line(&line.moves),
        Some(Problem::Empty) => "no moves".to_owned(),
        Some(Problem::NotPlayable(m)) => format!("{m} cannot be played"),
        Some(Problem::WrongSign(m)) => format!("{m} is not check or mate as claimed"),
    };
    format!("{} [unverified: {problem}]", line.quoted.trim())
}

/// `analyze_moves (Nxe5; O-O)`
fn show_call(name: &str, input: &Value) -> String {
    let lines: Vec<&str> = input["lines"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    if lines.is_empty() {
        name.to_owned()
    } else {
        format!("{name} ({})", lines.join("; "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_cannot_control_the_terminal() {
        assert_eq!(printable("a\u{1b}[2J\u{7}\r\n\tő"), "a[2J\n\tő");
    }
}
