import { describe, expect, it } from "vitest";
import { destinations, engineStatus, gameStatus, isPromotion } from "./moves";
import type { GameView } from "./view";

const moves = [
  { from: "e2", to: "e3", promotion: false },
  { from: "e2", to: "e4", promotion: false },
  { from: "a7", to: "a8", promotion: true },
];

const game: GameView = {
  at: { game: 0, node: 0 },
  fen: "",
  turn: "black",
  check: false,
  last_move: null,
  moves,
  tree: [],
  result: null,
};

describe("moves", () => {
  it("groups squares for the board", () => {
    expect(destinations(moves)).toEqual(
      new Map([
        ["e2", ["e3", "e4"]],
        ["a7", ["a8"]],
      ]),
    );
  });

  it("asks for a piece only when a pawn promotes", () => {
    expect(isPromotion(moves, "a7", "a8")).toBe(true);
    expect(isPromotion(moves, "e2", "e4")).toBe(false);
  });
});

describe("status", () => {
  it("names the side to move and the result", () => {
    expect(gameStatus(game)).toBe("Black to move");
    expect(gameStatus({ ...game, check: true })).toBe("Black to move, in check");
    expect(gameStatus({ ...game, check: true, result: "white_wins" })).toBe(
      "Checkmate, White wins",
    );
  });

  it("explains engine problems", () => {
    expect(engineStatus({ state: "ready", name: "Stockfish 19" })).toBe("Stockfish 19");
    expect(engineStatus({ state: "failed", message: "not found" })).toContain("not found");
  });
});
