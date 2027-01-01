// @vitest-environment jsdom
import { Chessground } from "@lichess-org/chessground";
import type { Config } from "@lichess-org/chessground/config";
import { flushSync, mount, unmount } from "svelte";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import Board from "./Board.svelte";
import { boardProps } from "./board-props.svelte";
import type { GameView } from "./view";

const api = vi.hoisted(() => ({ set: vi.fn(), selectSquare: vi.fn(), setAutoShapes: vi.fn(), destroy: vi.fn() }));
vi.mock("@lichess-org/chessground", () => ({ Chessground: vi.fn(() => api) }));

const game: GameView = {
  at: { game: 0, node: 1 },
  fen: "8/4P3/8/8/8/k7/8/K7 w - - 0 1",
  turn: "white",
  check: false,
  last_move: null,
  moves: [
    { from: "a1", to: "b1", promotion: false },
    { from: "e7", to: "e8", promotion: true },
  ],
  tree: [],
  result: null,
};

let props: ReturnType<typeof boardProps>;
let board: Record<string, unknown>;

beforeEach(() => {
  vi.clearAllMocks();
  props = boardProps(game);
  board = mount(Board, { target: document.body, props });
  flushSync();
  api.set.mockClear();
});

afterEach(() => unmount(board));

/** What the board calls after the user moved a piece. */
function move(from: string, to: string) {
  const config = vi.mocked(Chessground).mock.calls[0]![1] as Config;
  config.movable!.events!.after!(from as never, to as never, {} as never);
  flushSync();
}

it("leaves the board alone until the position changes", () => {
  // The same position in a new object, as it comes with every analysis.
  props.game = { ...game, moves: [...game.moves] };
  flushSync();
  expect(Chessground).toHaveBeenCalledTimes(1);
  expect(api.set).not.toHaveBeenCalled();

  props.game = { ...game, at: { game: 1, node: 1 } };
  flushSync();
  expect(api.set).toHaveBeenCalledTimes(1);
  props.orientation = "black";
  flushSync();
  expect(api.set).toHaveBeenCalledTimes(2);
  expect(Chessground).toHaveBeenCalledTimes(1);
});

it("shows the best move as an arrow without touching the pieces", () => {
  props.best = "e7e8q";
  flushSync();
  expect(api.setAutoShapes).toHaveBeenLastCalledWith([
    { orig: "e7", dest: "e8", brush: "paleBlue" },
  ]);
  props.best = undefined;
  flushSync();
  expect(api.setAutoShapes).toHaveBeenLastCalledWith([]);
  expect(api.set).not.toHaveBeenCalled();
});

it("sends a move, and takes it back if it was refused", async () => {
  move("a1", "b1");
  expect(props.onplay).toHaveBeenCalledWith(game.at, "a1b1");
  await Promise.resolve();
  expect(api.set).not.toHaveBeenCalled();

  props.onplay.mockResolvedValue(false);
  move("a1", "b1");
  await vi.waitFor(() => expect(api.set).toHaveBeenCalledTimes(1));
});

it("asks for a piece when a pawn promotes", () => {
  move("e7", "e8");
  expect(props.onplay).not.toHaveBeenCalled();
  document.querySelector<HTMLButtonElement>("[aria-label=Knight]")!.click();
  flushSync();
  expect(props.onplay).toHaveBeenCalledWith(game.at, "e7e8n");
  expect(document.querySelector("[role=dialog]")).toBeNull();
});

it("puts the pawn back when promoting is cancelled", () => {
  move("e7", "e8");
  window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }));
  flushSync();
  expect(document.querySelector("[role=dialog]")).toBeNull();
  expect(props.onplay).not.toHaveBeenCalled();
  expect(api.set).toHaveBeenCalledTimes(1);
});
