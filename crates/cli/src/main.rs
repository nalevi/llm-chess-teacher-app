mod find_engine;

use std::{error::Error, path::PathBuf, process::ExitCode, time::Duration};

use chess_core::GamePosition;
use clap::{Args, Parser, Subcommand, value_parser};
use uci::{Analysis, Analyzer, EngineConfig, Query};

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
}

#[derive(Args)]
struct AnalyzeArgs {
    /// Position to start from. Default: the starting position.
    #[arg(long)]
    fen: Option<String>,
    /// Moves to play first, for example "1. e4 e5 2. Nf3".
    #[arg(long)]
    moves: Option<String>,
    /// Number of lines to show.
    #[arg(long, default_value_t = 3, value_parser = value_parser!(u32).range(1..=10))]
    lines: u32,
    /// Thinking time in seconds.
    #[arg(long, default_value_t = 2, value_parser = value_parser!(u64).range(1..=3600))]
    time: u64,
    /// UCI engine to use. Default: an installed Stockfish.
    #[arg(long, env = "COACH_ENGINE")]
    engine: Option<PathBuf>,
    /// Print the result as JSON.
    #[arg(long)]
    json: bool,
}

#[tokio::main]
async fn main() -> ExitCode {
    let result = match Cli::parse().command {
        Commands::Analyze(args) => analyze(args).await,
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
    let mut position = match &args.fen {
        Some(fen) => GamePosition::from_fen(fen)?,
        None => GamePosition::new(),
    };
    if let Some(moves) = &args.moves {
        position.play_all(moves)?;
    }
    let path = args.engine.or_else(find_engine::find_engine).ok_or(
        "no Stockfish found. Install it (macOS: brew install stockfish) or pass --engine <path>",
    )?;

    let analyzer = Analyzer::start(EngineConfig::new(path)).await?;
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
