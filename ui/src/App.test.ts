// @vitest-environment jsdom
import { emit } from "@tauri-apps/api/event";
import { mockIPC, clearMocks } from "@tauri-apps/api/mocks";
import { flushSync, mount, unmount } from "svelte";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import App from "./App.svelte";
import type { View } from "./view";

vi.mock("@lichess-org/chessground", () => ({
  Chessground: () => ({ set() {}, selectSquare() {}, setAutoShapes() {}, destroy() {} }),
}));

const at = { game: 3, node: 1 };
const view: View = {
  game: {
    at,
    fen: "the position",
    turn: "black",
    check: false,
    last_move: null,
    moves: [],
    tree: [{ id: 1, parent: 0, san: "e4", number: 1, side: "white", children: [] }],
    result: null,
  },
  engine: { state: "failed", message: "it crashed" },
  analysis: {
    depth: 9,
    lines: [
      {
        score: "+0.20",
        moves: [
          { text: "1... e5", uci: "e7e5" },
          { text: "2. Nf3", uci: "g1f3" },
          { text: "Nc6", uci: "b8c6" },
        ],
      },
    ],
  },
  white_share: 0.5,
  line_count: 3,
};

let app: Record<string, unknown>;
let answer: ReturnType<typeof vi.fn<(command: string, args: unknown) => unknown>>;

beforeEach(async () => {
  // jsdom has no modal dialogs of its own.
  HTMLDialogElement.prototype.showModal ??= function (this: HTMLDialogElement) {
    this.open = true;
  };
  answer = vi.fn((command) => {
    if (command === "view") return view;
    if (command === "settings") return { engine: null, lines: 3, claude: "/opt/claude", level: "beginner" };
    return null;
  });
  mockIPC(answer, { shouldMockEvents: true });
  app = mount(App, { target: document.body });
  await vi.waitFor(() => expect(document.querySelector("main")).not.toBeNull());
});

afterEach(async () => {
  await unmount(app);
  clearMocks();
});

function button(text: string): HTMLButtonElement {
  const found = [...document.querySelectorAll("button")].find(
    (b) => b.textContent!.replace("\u00a0", " ").trim() === text,
  );
  expect(found, text).toBeDefined();
  return found!;
}

function press(key: string, target: EventTarget = document.body) {
  target.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true }));
}

function steps(): unknown[] {
  return answer.mock.calls.filter(([c]) => c === "step").map(([, args]) => args);
}

it("plays a best line up to the move clicked", () => {
  button("2. Nf3").click();
  expect(answer).toHaveBeenCalledWith("play", { at, moves: ["e7e5", "g1f3"] });
});

it("keeps the lines still under the mouse, but not for another position", async () => {
  const list = document.querySelector("[aria-label='Best lines'] ol")!;
  const send = async (node: number, score: string) => {
    const lines = [{ score, moves: [{ text: "1... c5", uci: "c7c5" }] }];
    const game = { ...view.game, at: { game: 3, node } };
    await emit("view", { ...view, game, analysis: { depth: 10, lines } });
    flushSync();
  };
  list.dispatchEvent(new Event("pointermove", { bubbles: true }));
  await send(1, "+0.30");
  expect(list.textContent).toContain("+0.20");
  list.dispatchEvent(new Event("pointerleave"));
  flushSync();
  expect(list.textContent).toContain("+0.30");

  list.dispatchEvent(new Event("pointermove", { bubbles: true }));
  await send(2, "+0.40");
  expect(list.textContent).toContain("+0.40");
});

it("goes to a move of the game", () => {
  button("1. e4").click();
  expect(answer).toHaveBeenCalledWith("go_to", { to: at });
});

it("walks through the game with the arrow keys", () => {
  for (const key of ["ArrowUp", "ArrowLeft", "ArrowRight", "ArrowDown", "a"]) press(key);
  expect(steps()).toEqual(["start", "back", "forward", "end"].map((step) => ({ step })));
});

it("leaves the arrow keys alone in text fields and dialogs", () => {
  press("ArrowLeft", document.querySelector("input")!);
  button("New game").click();
  flushSync();
  press("ArrowLeft");
  expect(steps()).toEqual([]);
});

it("keeps the dialog open until the position is right", async () => {
  const usual = answer.getMockImplementation()!;
  answer.mockImplementation((command, args) => {
    if (command === "new_game") throw "not a position";
    return usual(command, args);
  });
  button("New game").click();
  flushSync();
  expect(document.querySelector("dialog")!.textContent).toContain("will be lost");
  button("Start").click();
  await vi.waitFor(() =>
    expect(document.querySelector("dialog")!.textContent).toContain("not a position"),
  );
  answer.mockImplementation(usual);
  button("Start").click();
  await vi.waitFor(() => expect(document.querySelector("dialog")).toBeNull());
});

it("offers to restart an engine that failed", () => {
  expect(document.body.textContent).toContain("it crashed");
  button("Restart engine").click();
  expect(answer).toHaveBeenCalledWith("restart_engine", expect.anything());
});

it("changes the settings", async () => {
  button("Settings").click();
  await vi.waitFor(() => expect(document.querySelector("dialog")).not.toBeNull());
  const engine = document.querySelector<HTMLInputElement>("dialog input")!;
  engine.value = "/opt/engine";
  engine.dispatchEvent(new Event("input", { bubbles: true }));
  const lines = document.querySelector<HTMLSelectElement>("dialog select")!;
  lines.selectedIndex = 4;
  lines.dispatchEvent(new Event("change", { bubbles: true }));
  flushSync();
  button("Save").click();
  await vi.waitFor(() => expect(document.querySelector("dialog")).toBeNull());
  expect(answer).toHaveBeenCalledWith("change_settings", {
    // What the dialog does not show stays as it is.
    settings: { engine: "/opt/engine", lines: 5, claude: "/opt/claude", level: "beginner" },
  });
});
