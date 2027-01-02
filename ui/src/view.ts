// What Rust sends and takes. Keep in step with `crates/session/src`.

export type Color = "white" | "black";

export interface BoardMove {
  from: string;
  to: string;
  promotion: boolean;
}

/** A position in one of the games. Only Rust knows what the numbers mean. */
export interface Place {
  game: number;
  node: number;
}

export interface TreeMove {
  id: number;
  parent: number;
  san: string;
  number: number;
  side: Color;
  /** The first one continues the line, the others are variations. */
  children: number[];
}

export type Step = "start" | "back" | "forward" | "end";

export interface Settings {
  engine: string | null;
  lines: number;
  claude: string | null;
  level: "beginner" | "club" | "advanced";
}

export type GameResult = "white_wins" | "black_wins" | "stalemate";

export interface GameView {
  at: Place;
  fen: string;
  turn: Color;
  check: boolean;
  last_move: [string, string] | null;
  moves: BoardMove[];
  tree: TreeMove[];
  result: GameResult | null;
}

export type EngineView =
  | { state: "starting" }
  | { state: "ready"; name: string }
  | { state: "restarting"; message: string }
  | { state: "failed"; message: string };

export interface LineView {
  score: string;
  moves: { text: string; uci: string }[];
}

export interface View {
  game: GameView;
  engine: EngineView;
  analysis: { depth: number; lines: LineView[] } | null;
  white_share: number | null;
  line_count: number;
}
