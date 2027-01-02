// @vitest-environment jsdom
import { emit } from "@tauri-apps/api/event";
import { mockIPC, clearMocks } from "@tauri-apps/api/mocks";
import { flushSync, mount, unmount } from "svelte";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import App from "./App.svelte";
import type { ChatView, EntryView, View } from "./view";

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
    if (command === "chat") return { entries: [] };
    if (command === "settings") return { engine: null, lines: 3, claude: "/opt/claude", level: "beginner" };
    return null;
  });
  mockIPC(answer, { shouldMockEvents: true });
  app = mount(App, { target: document.body });
  await vi.waitFor(() => expect(document.querySelector("main")).not.toBeNull());
});

afterEach(async () => {
  await unmount(app);
  localStorage.clear();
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
  const [lines, level] = document.querySelectorAll<HTMLSelectElement>("dialog select");
  lines!.selectedIndex = 4;
  lines!.dispatchEvent(new Event("change", { bubbles: true }));
  level!.selectedIndex = 2;
  level!.dispatchEvent(new Event("change", { bubbles: true }));
  flushSync();
  button("Save").click();
  await vi.waitFor(() => expect(document.querySelector("dialog")).toBeNull());
  expect(answer).toHaveBeenCalledWith("change_settings", {
    settings: { engine: "/opt/engine", lines: 5, claude: "/opt/claude", level: "advanced" },
  });
});

const entry: EntryView = {
  id: 1,
  at: { game: 3, node: 0 },
  after: null,
  question: "What first?",
  answer: [
    { kind: "text", text: "Play " },
    {
      kind: "line",
      moves: [
        { text: "1. d4", uci: "d2d4" },
        { text: "d5", uci: "d7d5" },
      ],
    },
    { kind: "text", text: ", not " },
    { kind: "wrong_line", text: "Ke2", problem: "Ke2 cannot be played" },
  ],
  lookups: [],
  state: { state: "done" },
};

async function showChat(...entries: EntryView[]) {
  await emit("chat", { entries } satisfies ChatView);
  flushSync();
}

function type(question: string): HTMLTextAreaElement {
  const field = document.querySelector("textarea")!;
  field.value = question;
  field.dispatchEvent(new Event("input", { bubbles: true }));
  flushSync();
  return field;
}

it("asks about the position on the board", async () => {
  const field = type("Why?");
  for (const other of [{ shiftKey: true }, { isComposing: true }, { keyCode: 229 }]) {
    field.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, ...other }));
  }
  expect(answer.mock.calls.some(([command]) => command === "ask")).toBe(false);
  press("Enter", field);
  expect(answer).toHaveBeenCalledWith("ask", { at, question: "Why?" });
  await vi.waitFor(() => expect(field.value).toBe(""));
});

it("keeps a question that could not be asked", async () => {
  answer.mockImplementation(() => {
    throw "the coach needs a running engine";
  });
  const field = type("Why?");
  button("Ask").click();
  const section = field.closest("section")!;
  await vi.waitFor(() => expect(section.textContent).toContain("The coach needs a running engine"));
  expect(field.value).toBe("Why?");
});

it("asks one question at a time and can stop the answer", async () => {
  await showChat({ ...entry, answer: [], state: { state: "answering" } });
  expect(document.querySelector("[role=status]")!.textContent).toBe("Thinking…");
  press("Enter", type("And now?"));
  expect(button("Ask").disabled).toBe(true);
  expect(answer.mock.calls.some(([command]) => command === "ask")).toBe(false);
  button("Stop").click();
  expect(answer).toHaveBeenCalledWith("stop_answer", expect.anything());
  await showChat({ ...entry, state: { state: "stopped" } });
  expect(document.querySelector("article")!.textContent).toContain("Stopped");
  expect(button("Ask").disabled).toBe(false);
});

it("plays the lines of an answer from the position asked about", async () => {
  await showChat(entry);
  const text = document.querySelector(".answer")!.textContent!.replace("\u00a0", " ");
  expect(text).toBe("Play 1. d4 d5, not Ke2 (Ke2 cannot be played)");
  expect(button("d5").tabIndex).toBe(0);
  button("d5").click();
  expect(answer).toHaveBeenCalledWith("play_from", { from: entry.at, moves: ["d2d4", "d7d5"] });
  button("At the start").click();
  expect(answer).toHaveBeenCalledWith("go_to", { to: entry.at });
});

it("hides the chat and remembers it", () => {
  type("Half a question");
  button("Hide").click();
  flushSync();
  const section = document.querySelector("textarea")!.closest("section")!;
  expect(section.hidden).toBe(true);
  expect(localStorage.getItem("chat-hidden")).toBe("yes");
  button("Show coach").click();
  flushSync();
  expect(section.hidden).toBe(false);
  expect(document.querySelector("textarea")!.value).toBe("Half a question");
});
