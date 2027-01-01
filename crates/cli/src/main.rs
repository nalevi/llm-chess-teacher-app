mod ask;

use std::{error::Error, path::PathBuf, process::ExitCode, time::Duration};

use chess_core::GamePosition;
use clap::{Args, Parser, Subcommand, value_parser};
use uci::{Analysis, Analyzer, EngineConfig, Query, find_program};

/// Chess coach, command-line version.
#[derive(Parser)]
#[command(version)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Show the engine's best lines for a position.
    Analyze(AnalyzeArgs),
    /// Ask the coach about a position. Uses your Claude subscription.
    Ask(ask::AskArgs),
    /// Show what can be read off the board without an engine.
    Facts(FactsArgs),
}

#[derive(Args)]
struct PositionArgs {
    /// Position to start from. Default: the starting position.
    #[arg(long)]
    fen: Option<String>,
    /// Moves to play first, for example "1. e4 e5 2. Nf3".
    #[arg(long)]
    moves: Option<String>,
}

impl PositionArgs {
    fn position(&self) -> Result<GamePosition, Box<dyn Error>> {
        let mut position = match &self.fen {
            Some(fen) => GamePosition::from_fen(fen)?,
            None => GamePosition::new(),
        };
        if let Some(moves) = &self.moves {
            position.play_all(moves)?;
        }
        Ok(position)
    }
}

#[derive(Args)]
struct EngineArgs {
    /// UCI engine to use. Default: an installed Stockfish.
    #[arg(long, env = "COACH_ENGINE")]
    engine: Option<PathBuf>,
}

impl EngineArgs {
    async fn start(self) -> Result<Analyzer, Box<dyn Error>> {
        let path = self.engine.or_else(|| find_program("stockfish")).ok_or(
            "no Stockfish found. Install it (macOS: brew install stockfish) or pass --engine <path>",
        )?;
        Ok(Analyzer::start(EngineConfig::new(path)).await?)
    }
}

#[derive(Args)]
struct FactsArgs {
    #[command(flatten)]
    position: PositionArgs,
    /// Print the result as JSON.
    #[arg(long)]
    json: bool,
}

#[derive(Args)]
struct AnalyzeArgs {
    #[command(flatten)]
    position: PositionArgs,
    /// Number of lines to show.
    #[arg(long, default_value_t = 3, value_parser = value_parser!(u32).range(1..=10))]
    lines: u32,
    /// Thinking time in seconds.
    #[arg(long, default_value_t = 2, value_parser = value_parser!(u64).range(1..=3600))]
    time: u64,
    #[command(flatten)]
    engine: EngineArgs,
    /// Print the result as JSON.
    #[arg(long)]
    json: bool,
}

#[tokio::main]
async fn main() -> ExitCode {
    let result = match Cli::parse().command {
        Commands::Analyze(args) => analyze(args).await,
        Commands::Ask(args) => ask::ask(args).await,
        Commands::Facts(args) => facts(&args),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

async fn analyze(args: AnalyzeArgs) -> Result<(), Box<dyn Error>> {
    let position = args.position.position()?;
    let analyzer = args.engine.start().await?;
    let result = analyzer
        .query(Query {
            position: position.clone(),
            lines: args.lines,
            time: Duration::from_secs(args.time),
            depth: None,
        })
        .await;
    let engine = analyzer.engine_info().name.clone();
    analyzer.shutdown().await;
    let analysis = result?;

    if args.json {
        println!("{}", serde_json::to_string_pretty(&*analysis)?);
    } else {
        print_analysis(&engine, &position, &analysis);
    }
    Ok(())
}

fn facts(args: &FactsArgs) -> Result<(), Box<dyn Error>> {
    let position = args.position.position()?;
    let facts = position.facts();
    if args.json {
        println!("{}", serde_json::to_string_pretty(&facts)?);
    } else {
        println!("{}\n", position.fen());
        for sentence in facts.sentences() {
            println!("- {sentence}");
        }
    }
    Ok(())
}

fn print_analysis(engine: &str, position: &GamePosition, analysis: &Analysis) {
    println!("{engine}, depth {}", analysis.depth);
    println!("{}", analysis.fen);
    println!("Scores are from White's point of view.\n");
    for (i, line) in analysis.lines.iter().enumerate() {
        let shown = &line.san[..line.san.len().min(10)];
        println!(
            "{}. {:>6}  {}",
            i + 1,
            line.score.to_string(),
            position.number_line(shown)
        );
    }
}
