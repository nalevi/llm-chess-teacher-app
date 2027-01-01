import { expect, it } from "vitest";
import { arrange, type Item } from "./move-list";
import type { TreeMove } from "./view";

/** Each move is given as its text and the index of the move before it. */
function game(...moves: [string, number][]): TreeMove[] {
  const ply = (id: number): number => (id === 0 ? 0 : ply(moves[id - 1]![1]) + 1);
  return moves.map(([san, parent], i) => ({
    id: i + 1,
    parent,
    san,
    number: Math.ceil(ply(i + 1) / 2),
    side: ply(i + 1) % 2 === 1 ? "white" : "black",
    children: moves.flatMap(([, p], j) => (p === i + 1 ? [j + 1] : [])),
  }));
}

function text(items: Item[]): string {
  return items
    .map((i) => (i.kind === "move" ? i.text.replace("\u00a0", " ") : `(${text(i.items)})`))
    .join(" ");
}

it("numbers a plain game", () => {
  expect(arrange([])).toEqual([]);
  expect(text(arrange(game(["e4", 0], ["e5", 1], ["Nf3", 2])))).toBe("1. e4 e5 2. Nf3");
});

it("puts variations after the move they replace", () => {
  const moves = game(
    ["e4", 0], // 1
    ["e5", 1], // 2
    ["Nf3", 2], // 3
    ["c5", 1], // 4, instead of 1... e5
    ["Nc3", 4], // 5
    ["c3", 4], // 6, instead of 2. Nc3
    ["d4", 0], // 7, instead of 1. e4
    ["Nc6", 3], // 8
  );
  expect(text(arrange(moves))).toBe("1. e4 (1. d4) 1... e5 (1... c5 2. Nc3 (2. c3)) 2. Nf3 Nc6");
});
