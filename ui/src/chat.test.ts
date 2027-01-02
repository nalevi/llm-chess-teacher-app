import { expect, it } from "vitest";
import { progress, repeatedMoves, sentence } from "./chat";
import type { PartView } from "./view";

it("says what the coach is doing", () => {
  const moves = { tool: "analyze_moves", lines: ["Nxe5 Qd4", "O-O"] };
  expect(progress([], false)).toBe("Thinking…");
  expect(progress([moves], false)).toBe("Checking Nxe5 Qd4; O-O…");
  expect(progress([moves, { tool: "get_threat", lines: [] }], false)).toBe(
    "Checking the opponent's threat…",
  );
  expect(progress([{ tool: "something_new", lines: [] }], false)).toBe("Checking the position…");
  expect(progress([moves], true)).toBe("Writing…");
});

it("starts messages with a capital letter", () => {
  expect(sentence("the coach is busy")).toBe("The coach is busy");
  expect(sentence("")).toBe("");
});

it("finds the moves that repeat the line before", () => {
  const line = (...moves: string[]): PartView => ({
    kind: "line",
    moves: moves.map((uci) => ({ text: uci, uci })),
  });
  const text: PartView = { kind: "text", text: "then" };
  expect(
    repeatedMoves([line("a", "b"), text, line("a", "b", "c"), line("a", "x", "c"), line("a")]),
  ).toEqual([0, 0, 2, 1, 0]);
});
