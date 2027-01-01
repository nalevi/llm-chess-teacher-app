use chess_core::{BoardMove, Color, GameOver, GamePosition, GameTree, NodeId, TreeMove};
use serde::{Deserialize, Serialize};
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
    /// How many lines are wanted. There are fewer if there are fewer moves.
    pub line_count: u32,
}

/// Names a position in one of the games of a session. A [`NodeId`] alone could
/// mean a position in a game that has been replaced.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    pub game: u64,
    pub node: NodeId,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GameView {
    /// Names the position shown. The window sends it along with a move.
    pub at: Place,
    pub fen: String,
    /// `"white"` or `"black"`.
    pub turn: &'static str,
    pub check: bool,
    /// The squares of the move that led here.
    pub last_move: Option<[String; 2]>,
    /// What can be played here.
    pub moves: Vec<BoardMove>,
    /// The whole game with its variations, for the move list.
    pub tree: Vec<TreeMove>,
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
    pub moves: Vec<LineMove>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LineMove {
    /// With its move number where one is needed: `1... e5`, `2. Nf3`, `Nc6`.
    pub text: String,
    /// For playing it.
    pub uci: String,
}

impl View {
    pub(crate) fn new(
        game_id: u64,
        game: &GameTree,
        engine: &EngineView,
        analysis: Option<&Analysis>,
        line_count: u32,
    ) -> Self {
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
                at: Place {
                    game: game_id,
                    node: game.current(),
                },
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
                tree: game.moves(),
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
                        moves: position
                            .numbered_moves(&line.san)
                            .into_iter()
                            .zip(&line.uci)
                            .map(|(text, uci)| LineMove {
                                text,
                                uci: uci.clone(),
                            })
                            .collect(),
                    })
                    .collect(),
            }),
            white_share,
            line_count,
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
