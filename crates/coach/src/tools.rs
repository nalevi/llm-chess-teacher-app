//! The chess tools an LLM can call.
//!
//! None of them changes the game, picks an engine or touches files.

use std::sync::Arc;

use axum::http::request::Parts;
use chess_core::{Color, GamePosition, Role, split_moves};
use rmcp::{
    ErrorData, ServerHandler,
    handler::server::{tool::Extension, wrapper::Parameters},
    model::{CallToolResult, ContentBlock, ServerCapabilities, ServerConfig},
    schemars, tool, tool_handler, tool_router,
};

use crate::{question::Question, wording};

/// Each line costs engine time, during which live analysis stands still.
const MAX_LINES: usize = 4;
const MAX_MOVES_PER_LINE: usize = 20;

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct AnalyzeMovesRequest {
    /// Up to 4 lines, each starting from the current position. A line is one
    /// or more moves in SAN separated by spaces, for example "Nxe5" or
    /// "Nxe5 Nxe5 d4".
    lines: Vec<String>,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct ChessTools;

#[tool_router]
impl ChessTools {
    #[tool(
        description = "The position the question is about: FEN, pieces, moves so far and all legal moves.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    fn get_position(
        &self,
        Extension(request): Extension<Parts>,
    ) -> Result<CallToolResult, ErrorData> {
        Ok(success(describe_position(&question(&request)?.position)))
    }

    #[tool(
        description = "The engine's evaluation of the position and its best lines.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn get_analysis(
        &self,
        Extension(request): Extension<Parts>,
    ) -> Result<CallToolResult, ErrorData> {
        let q = question(&request)?;
        if let Some(over) = wording::game_over(&q.position) {
            return Ok(success(over));
        }
        Ok(match q.analysis().await {
            Ok(a) => success(wording::analysis(&q.position, &a)),
            Err(e) => failure(e.to_string()),
        })
    }

    #[tool(
        description = "Facts read off the board: hanging pieces, pins, material, pawn structure, files and king safety. They do not look ahead; use analyze_moves to see whether something works.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    fn get_position_facts(
        &self,
        Extension(request): Extension<Parts>,
    ) -> Result<CallToolResult, ErrorData> {
        Ok(success(bullets(
            &question(&request)?.position.facts().sentences(),
        )))
    }

    #[tool(
        description = "Tries out moves or whole lines: the evaluation afterwards, the best reply, and what is hanging or pinned then. Use it for every \"what if\" and \"why not\" question.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn analyze_moves(
        &self,
        Extension(request): Extension<Parts>,
        Parameters(AnalyzeMovesRequest { lines }): Parameters<AnalyzeMovesRequest>,
    ) -> Result<CallToolResult, ErrorData> {
        let q = question(&request)?;
        if lines.is_empty() || lines.len() > MAX_LINES {
            return Ok(failure(format!("Give 1 to {MAX_LINES} lines.")));
        }
        let mut reports = Vec::new();
        let mut any_ok = false;
        for line in &lines {
            let report = analyze_line(&q, line).await;
            any_ok |= report.is_ok();
            let (Ok(text) | Err(text)) = report;
            reports.push(text);
        }
        let text = reports.join("\n\n");
        Ok(if any_ok { success(text) } else { failure(text) })
    }

    #[tool(
        description = "What the opponent would play if the side to move could pass, which shows what they threaten. Not available in check.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn get_threat(
        &self,
        Extension(request): Extension<Parts>,
    ) -> Result<CallToolResult, ErrorData> {
        let q = question(&request)?;
        if let Some(over) = wording::game_over(&q.position) {
            return Ok(success(over));
        }
        let Some(passed) = q.position.passed() else {
            return Ok(failure(format!(
                "{} is in check, so passing is not possible. The check is the threat.",
                wording::side(q.position.turn())
            )));
        };
        let opponent = wording::side(passed.turn());
        if passed.game_over().is_some() {
            return Ok(success(format!("{opponent} would have no legal move.")));
        }
        Ok(match q.what_if(&passed).await {
            Ok(a) => success(format!(
                "If {} passed, {opponent}'s best move would be {}.\n{}",
                wording::side(q.position.turn()),
                a.lines[0].san[0],
                wording::line(&passed, &a.lines[0]),
            )),
            Err(e) => failure(e.to_string()),
        })
    }
}

#[tool_handler]
impl ServerHandler for ChessTools {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build()).with_instructions(
            "Chess tools for one fixed position. Evaluations are in pawns from White's point of \
             view: positive is good for White.",
        )
    }
}

/// The server attaches the question after checking the token, so a missing one
/// is a mistake in this program.
fn question(request: &Parts) -> Result<Arc<Question>, ErrorData> {
    request
        .extensions
        .get::<Arc<Question>>()
        .cloned()
        .ok_or_else(|| ErrorData::internal_error("no question attached to the request", None))
}

async fn analyze_line(q: &Question, line: &str) -> Result<String, String> {
    let mut position = q.position.clone();
    let mut played = Vec::new();
    for token in split_moves(line).take(MAX_MOVES_PER_LINE + 1) {
        if played.len() == MAX_MOVES_PER_LINE {
            return Err(format!(
                "A line may have at most {MAX_MOVES_PER_LINE} moves."
            ));
        }
        let san = position.play(token).map_err(|e| {
            let context = if played.is_empty() {
                String::new()
            } else {
                format!("After {}: ", q.position.number_line(&played))
            };
            format!("{context}{e}")
        })?;
        played.push(san);
    }
    if played.is_empty() {
        return Err("A line needs at least one move.".to_owned());
    }

    let mut out = format!("After {}:\n", q.position.number_line(&played));
    if let Some(over) = wording::game_over(&position) {
        out.push_str(&over);
        return Ok(out);
    }
    let result = q.what_if(&position).await.map_err(|e| e.to_string())?;
    let best = &result.lines[0];
    out.push_str(&format!(
        "Evaluation and best reply: {}",
        wording::line(&position, best)
    ));
    // Only a single move can be compared with the best one.
    if played.len() == 1 {
        let before = q.analysis().await.map_err(|e| e.to_string())?;
        if let Some(text) = wording::comparison(q.position.turn(), &before.lines[0], best.score) {
            out.push_str(&format!("\n{text}"));
        }
    }
    let tactics = position.facts().tactics();
    if !tactics.is_empty() {
        out.push_str(&format!("\nOn the board then:\n{}", bullets(&tactics)));
    }
    Ok(out)
}

pub(crate) fn describe_position(position: &GamePosition) -> String {
    let mut out = format!(
        "FEN: {}\n{} to move.\n",
        position.fen(),
        wording::side(position.turn())
    );
    let pieces = position.pieces();
    for side in [Color::White, Color::Black] {
        let of = |role| {
            let squares: Vec<String> = pieces
                .iter()
                .filter(|p| p.side == side && p.role == role)
                .map(|p| p.square.to_string())
                .collect();
            squares.join(" ")
        };
        let groups: Vec<String> = [
            ("king", Role::King),
            ("queen", Role::Queen),
            ("rook", Role::Rook),
            ("bishop", Role::Bishop),
            ("knight", Role::Knight),
            ("pawn", Role::Pawn),
        ]
        .into_iter()
        .map(|(name, role)| (name, of(role)))
        .filter(|(_, squares)| !squares.is_empty())
        .map(|(name, squares)| format!("{name} {squares}"))
        .collect();
        out.push_str(&format!("{}: {}\n", wording::side(side), groups.join(", ")));
    }
    let history = position.history();
    if !history.is_empty() {
        out.push_str(&format!(
            "Moves so far: {}\n",
            position.start().number_line(&history)
        ));
    }
    match wording::game_over(position) {
        Some(over) => out.push_str(&over),
        None => out.push_str(&format!(
            "Legal moves: {}",
            position.legal_moves().join(", ")
        )),
    }
    out
}

pub(crate) fn bullets(sentences: &[String]) -> String {
    let lines: Vec<String> = sentences.iter().map(|s| format!("- {s}")).collect();
    lines.join("\n")
}

fn success(text: String) -> CallToolResult {
    CallToolResult::success(vec![ContentBlock::text(text)])
}

/// Something the LLM can react to, unlike a protocol error.
fn failure(text: String) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(text)])
}
