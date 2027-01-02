# LLM chess teacher

A desktop chess analyzer with a built-in LLM coach. The engine judges the
position, the coach explains it.

**Status:** early. There is a window with a board, live engine analysis and the
coach's chat, and a command-line tool. The design and the build order are in
[ARCHITECTURE.md](ARCHITECTURE.md).

## Try it

You need Rust 1.97 or newer (`rustup update`) and a UCI engine, for example
`brew install stockfish`.

### The app

It also needs [Node.js](https://nodejs.org) 24 or newer, and on Linux the
[libraries for Tauri](https://v2.tauri.app/start/prerequisites/#linux).

```sh
npm --prefix ui install
npm --prefix ui run app
```

The arrow on the board is the engine's best move for the side to move. Click a
move in the best lines to play the line up to there. The arrow keys walk
through the game: ← and → by one move, ↑ to the start, ↓ to the end. Playing
another move from an earlier position adds a variation.

Ask the coach about the position on the board in the column on the right. Click a
move in an answer to play the line up to there, or the label above a question to
go back to its position. The settings say how much chess the coach may assume.

### The coach

The coach needs [Claude Code](https://code.claude.com/docs), installed
(`brew install --cask claude-code`) and signed in with a Claude subscription
(`claude auth login`). Questions count towards the limits of your plan.

### The command line

```sh
cargo run -p cli -- analyze
cargo run -p cli -- analyze --moves "1. e4 e5 2. Nf3 Nc6 3. Bb5" --lines 3 --time 5
cargo run -p cli -- analyze --fen "6k1/5ppp/8/8/8/8/8/R3K3 w - - 0 1" --json
```

Ask the coach:

```sh
cargo run -p cli -- ask "Why not take on e5?" --moves "1. e4 e5 2. Nf3 Nc6 3. Bb5 a6 4. Bxc6 dxc6"
cargo run -p cli -- ask "What is my plan here?" --level beginner --fen "<FEN>"
```

What can be read off the board without an engine, such as hanging pieces, pins
and pawn structure:

```sh
cargo run -p cli -- facts --moves "1. d4 d5 2. c4 e6 3. Nc3 Nf6 4. Bg5"
```

Stockfish is found automatically in the usual places. For another engine, use
the app's settings, set `COACH_ENGINE`, or pass `--engine <path>` on the command
line.

## Develop

| Crate | Purpose |
|---|---|
| `crates/chess-core` | Positions, moves, notation, position facts |
| `crates/uci` | Engine process, protocol, analysis scheduling |
| `crates/coach` | Chess tools for an LLM (MCP), Claude Code backend, prompt, checks on answers |
| `crates/session` | The open game, its live analysis and the chat, as the window shows them |
| `crates/cli` | The `coach` command-line tool |
| `src-tauri` | The desktop app: window, commands, events |
| `ui` | What the window shows (Svelte, chessground) |

```sh
cargo test --workspace
COACH_ENGINE=/opt/homebrew/bin/stockfish cargo test -p uci -p coach --test stockfish
```

The first command needs no engine; it uses a scripted fake one.

```sh
npm --prefix ui run check
npm --prefix ui test
```

## License

GPL-3.0-or-later
