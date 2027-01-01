// What Rust sends. Keep in step with `crates/session/src/view.rs`.

export type Color = "white" | "black";

export interface BoardMove {
  from: string;
  to: string;
  promotion: boolean;
}

export type GameResult = "white_wins" | "black_wins" | "stalemate";

export interface GameView {
  node: number;
  fen: string;
  turn: Color;
  check: boolean;
  last_move: [string, string] | null;
  moves: BoardMove[];
  result: GameResult | null;
}

export type EngineView =
  | { state: "starting" }
  | { state: "ready"; name: string }
  | { state: "restarting"; message: string }
  | { state: "failed"; message: string };

export interface LineView {
  score: string;
  moves: string;
}

export interface View {
  game: GameView;
  engine: EngineView;
  analysis: { depth: number; lines: LineView[] } | null;
  white_share: number | null;
}
