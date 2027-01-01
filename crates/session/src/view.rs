use chess_core::{BoardMove, Color, GameOver, GamePosition, GameTree, NodeId};
use serde::Serialize;
use uci::Analysis;

/// Everything the window shows.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct View {
    pub game: GameView,
    pub engine: EngineView,
    /// `None` until the engine has a result for the current position.
    pub analysis: Option<AnalysisView>,
    /// White's share of the evaluation bar, from 0 to 1. `None` while unknown.
    pub white_share: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GameView {
    /// Names the position shown. The window sends it along with a move.
    pub node: NodeId,
    pub fen: String,
    /// `"white"` or `"black"`.
    pub turn: &'static str,
    pub check: bool,
    /// The squares of the move that led here.
    pub last_move: Option<[String; 2]>,
    pub moves: Vec<BoardMove>,
    pub result: Option<GameResult>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GameResult {
    WhiteWins,
    BlackWins,
    Stalemate,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum EngineView {
    Starting,
    Ready { name: String },
    Restarting { message: String },
    Failed { message: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AnalysisView {
    pub depth: u32,
    /// Best line first.
    pub lines: Vec<LineView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LineView {
    /// From White's point of view, for example `+0.35` or `#-3`.
    pub score: String,
    /// With move numbers: `1... e5 2. Nf3`.
    pub moves: String,
}

impl View {
    pub(crate) fn new(game: &GameTree, engine: &EngineView, analysis: Option<&Analysis>) -> Self {
        let position = game.position();
        let result = result(position);
        let white_share = match result {
            Some(GameResult::WhiteWins) => Some(1.0),
            Some(GameResult::BlackWins) => Some(0.0),
            Some(GameResult::Stalemate) => Some(0.5),
            None => analysis
                .and_then(|a| a.lines.first())
                .map(|line| line.score.white_share()),
        };
        Self {
            game: GameView {
                node: game.current(),
                fen: position.fen(),
                turn: match position.turn() {
                    Color::White => "white",
                    Color::Black => "black",
                },
                check: position.is_check(),
                last_move: position
                    .last_move()
                    .map(|(from, to)| [from.to_string(), to.to_string()]),
                moves: position.board_moves(),
                result,
            },
            engine: engine.clone(),
            analysis: analysis.map(|analysis| AnalysisView {
                depth: analysis.depth,
                lines: analysis
                    .lines
                    .iter()
                    .map(|line| LineView {
                        score: line.score.to_string(),
                        moves: position.number_line(&line.san),
                    })
                    .collect(),
            }),
            white_share,
        }
    }
}

fn result(position: &GamePosition) -> Option<GameResult> {
    Some(match (position.game_over()?, position.turn()) {
        (GameOver::Stalemate, _) => GameResult::Stalemate,
        (GameOver::Checkmate, Color::White) => GameResult::BlackWins,
        (GameOver::Checkmate, Color::Black) => GameResult::WhiteWins,
    })
}
