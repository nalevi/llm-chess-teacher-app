import type { BoardMove, EngineView, GameView, Step } from "./view";

/** Legal moves in the form the board wants: from each square to others. */
export function destinations(moves: BoardMove[]): Map<string, string[]> {
  const map = new Map<string, string[]>();
  for (const { from, to } of moves) {
    map.set(from, [...(map.get(from) ?? []), to]);
  }
  return map;
}

export function isPromotion(moves: BoardMove[], from: string, to: string): boolean {
  return moves.some((m) => m.from === from && m.to === to && m.promotion);
}

/** What is going on in the game, in words. */
export function gameStatus({ result, turn, check }: GameView): string {
  switch (result) {
    case "white_wins":
      return "Checkmate, White wins";
    case "black_wins":
      return "Checkmate, Black wins";
    case "stalemate":
      return "Stalemate, a draw";
    default: {
      const side = turn === "white" ? "White" : "Black";
      return check ? `${side} to move, in check` : `${side} to move`;
    }
  }
}

export function engineStatus(engine: EngineView): string {
  switch (engine.state) {
    case "starting":
      return "Starting the engine";
    case "ready":
      return engine.name;
    case "restarting":
      return `The engine stopped and is starting again: ${engine.message}`;
    case "failed":
      return `No engine: ${engine.message}`;
  }
}

const STEPS: Record<string, Step> = {
  ArrowUp: "start",
  ArrowLeft: "back",
  ArrowRight: "forward",
  ArrowDown: "end",
};

/** Where a key leads in the game. Nowhere if it is meant for something else. */
export function stepFor(event: KeyboardEvent): Step | undefined {
  const { key, target, altKey, ctrlKey, metaKey, shiftKey } = event;
  const typing = target instanceof Element && target.closest("input, select, textarea");
  return typing || altKey || ctrlKey || metaKey || shiftKey ? undefined : STEPS[key];
}
