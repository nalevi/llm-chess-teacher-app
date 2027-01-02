# LLM chess teacher

Desktop chess analyzer with an LLM coach. The engine judges, Rust code extracts
facts, the LLM explains. The LLM never calculates chess itself.

Read `ARCHITECTURE.md` before design work. It holds the stack, the MCP tool list,
the Claude Code backend (section 5) and the build order (section 12).

## Owner's decisions

- GPL-3.0 is fine long term.
- First LLM backend: Claude through the owner's **Claude Pro subscription**, by
  running the installed `claude -p`. No API key. Local models later; this machine
  cannot run them.
- macOS first in development, but as platform-independent as possible (Windows,
  Linux). Platform-specific code stays in one small module.
- Stack: Rust, Tauri 2, Svelte 5 + TypeScript, chessground, shakmaty, rmcp.

## Current state (2026-12-27)

Step 1 of 5 is done: `chess-core`, `uci` (engine process, scheduler, cache,
restart) and the `coach analyze` command.

Step 2 of 5 is done as well. Position facts (`GamePosition::facts`, shown by
`coach facts`) are static and never search ahead; "hanging" comes from
playing out the captures on one square.

`crates/coach` has the MCP tools, their server, the line checker, the
Claude Code backend and the prompt (`prompt.rs`), used by `coach ask`.
`ToolServer::open` gives a token for one question; the tools find their position
through it. Tests use `crates/coach/fake-claude`, which checks its arguments.

The owner judged the answers on 12 varied positions: all correct except one
partly. After three prompt changes they preferred the new answers. Do not change the
prompt to suit your own judgement; let the owner compare old and new answers.
Known weak spots: threats written as lines (marked unverified), and now and then
a line that does not start from the position asked about but happens to be
playable, which the line checker cannot notice.

Verified:
- Build and tests on macOS (locally and in CI), Linux and Windows (in CI).
- Real-engine tests against Stockfish 19 on macOS, and Stockfish 16 earlier.

Not verified yet:
- A real engine on Windows. CI runs only the fake-engine tests there.
- The window on Windows and Linux. CI builds it, nobody has looked at it.

Step 3 of 5 is done: the desktop app with board, evaluation bar, best lines, move
list with variations, FEN, settings and engine restart (`src-tauri`, `ui`).
Tauri 2; needs Node.js 24. CI builds it on all three systems.

`crates/session` holds the game, the live analysis and the settings file without
Tauri. It publishes one complete `View` after every change, so the window never
mixes two positions; `ui/src/view.ts` mirrors its types by hand. The window only
draws views and sends commands.

- Views arrive about ten times a second. The board may only be touched when the
  position or orientation changes, or a selected piece is let go. The best lines
  hold still while the mouse is over them.
- The window names a position by its `Place` (game and node). A `NodeId` alone
  could belong to a game that was replaced.
- Engine choice: settings, then `COACH_ENGINE`, then an installed Stockfish.

## Next: step 4, the coach's chat in the window

Three pull requests, each reviewed by the owner before the next one starts:

1. Done: the conversation in `crates/session` (`chat.rs`) and the app's commands
   for it. Published apart from `View`, because both change often. Each question
   starts its own `Coach`, so no tool server runs between questions. The last
   three answered questions are sent along; a first question is sent as in step 2.
2. Done: the chat in the window (`Chat.svelte`): a column of its own that can be
   hidden, clickable lines (`play_from`), stop, and the coach's level and Claude
   Code's path in the settings. The list follows an answer as it grows, but keeps
   its question in sight.
3. Arrows: pointing at a line shows its first move; a `show_on_board` tool. This
   changes the tools and maybe the prompt, so the owner compares answers.

After that: PGN, engine settings window, board themes (`ARCHITECTURE.md`,
section 12).

## Step 2, coach in the terminal (done)

Lives in `crates/coach` and the `ask` command of the CLI.

1. Done: position facts in `chess-core`: material, hanging pieces, pins, pawn
   structure, king safety, phase.
2. Done: MCP server with rmcp over localhost HTTP. One token per question, tied to the
   position the question was asked about.
3. Done: Claude Code backend behind a trait. Do not use `--bare`, it ignores the
   subscription login. `ANTHROPIC_*` variables are removed from the child's
   environment.
4. Done: line checker. The LLM must write lines as `[[Nxe5 Nxe5 d4]]`, starting
   from the position asked about; the prompt has to say so.
5. Done: a fake `claude` program for tests, so CI needs no account.
6. Done: the owner judged the explanations on real positions.

## Rules

- Scores in public APIs are always from White's point of view.
- Text from outside (FEN, moves) goes through `GamePosition` before it reaches
  the engine. Stockfish 19 exits on invalid input.
- Only the scheduler's worker talks to the engine; never send a position before
  the previous search's `bestmove`.
- MCP tools never change the game, choose an engine or touch files.
- The core crates must not depend on Tauri.

## Commands

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
COACH_ENGINE=/opt/homebrew/bin/stockfish cargo test -p uci -p coach --test stockfish
npm --prefix ui run check
npm --prefix ui test
npm --prefix ui run app                                  # run the app
npm --prefix ui run app:build -- --debug --no-bundle     # build it as CI does
```

Before a pull request, let the `rust-reviewer` agent (`.claude/agents`) review the
branch. It runs on a cheap model, so check its findings before acting on them.

All must pass before a step counts as done. `crates/uci/fake-engine` is a
scripted engine that fails on protocol mistakes; extend it for new engine tests.
