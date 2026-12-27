# LLM chess teacher

A desktop chess analyzer with a built-in LLM coach. The engine judges the
position, the coach explains it.

**Status:** early. So far there is engine handling and a command-line tool. The
design and the build order are in [ARCHITECTURE.md](ARCHITECTURE.md).

## Try it

You need Rust 1.97 or newer (`rustup update`) and a UCI engine, for example
`brew install stockfish`.

```sh
cargo run -p cli -- analyze
cargo run -p cli -- analyze --moves "1. e4 e5 2. Nf3 Nc6 3. Bb5" --lines 3 --time 5
cargo run -p cli -- analyze --fen "6k1/5ppp/8/8/8/8/8/R3K3 w - - 0 1" --json
```

What can be read off the board without an engine, such as hanging pieces, pins
and pawn structure:

```sh
cargo run -p cli -- facts --moves "1. d4 d5 2. c4 e6 3. Nc3 Nf6 4. Bg5"
```

Stockfish is found automatically in the usual places. For another engine, pass
`--engine <path>` or set `COACH_ENGINE`.

## Develop

| Crate | Purpose |
|---|---|
| `crates/chess-core` | Positions, moves, notation, position facts |
| `crates/uci` | Engine process, protocol, analysis scheduling |
| `crates/coach` | Chess tools for an LLM (MCP), checks on its answers |
| `crates/cli` | The `coach` command-line tool |

```sh
cargo test --workspace
COACH_ENGINE=/opt/homebrew/bin/stockfish cargo test -p uci -p coach --test stockfish
```

The first command needs no engine; it uses a scripted fake one.

## License

GPL-3.0-or-later
