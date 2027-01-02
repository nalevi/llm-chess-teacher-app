# Architecture overview

Status: **steps 1 and 2 of 5 implemented** (engine handling, coach and command-line tool) · 2026-12-27

A small desktop chess analyzer with a board, an evaluation bar, the engine's best lines, and a chat window where an LLM coach explains the current position. Any UCI engine can be plugged in. The coach gets its chess facts from the app through MCP tools.

## 1. Decision summary

| Concern | Choice | Main reason |
|---|---|---|
| Core language | **Rust** | One of your strongest languages; good fit for supervising processes and concurrent streams |
| Desktop shell | **Tauri 2** | Rust backend with a web UI, using the system webview instead of shipping a browser |
| UI | **TypeScript + Svelte 5** | Little boilerplate; the UI stays a thin view |
| Board widget | **chessground** (Lichess) | Arrows, highlights and drag and drop built in; about 10 KB gzipped |
| Chess rules, FEN, SAN, PGN | **shakmaty + pgn-reader** | Mature Rust crates used for move legality and parsing |
| UCI | **Own small client** on `tokio::process` | We use a small part of the protocol and need full control of its lifecycle |
| MCP | **rmcp** (official Rust SDK) | Client and server in one crate, with in-memory and HTTP transports |
| LLM access, v1 | **Claude Code CLI**, installed and signed in by the user | Works with a Claude Pro subscription, no API key needed |
| LLM access, later | **genai**, behind the same interface | API keys and local models |
| Platforms | **macOS, Windows, Linux** from one codebase | Developed on macOS; CI builds and tests all three from step 1 |
| Engine | **Stockfish 19** by default, user-replaceable | Not bundled in v1; the user points the app at a binary |

Three design decisions matter more than the libraries:

1. **The LLM never calculates chess.** The engine judges, Rust code extracts facts, and the LLM explains.
2. **Tools are defined once, as MCP tools.** Every LLM backend, and any external MCP client, uses the same ones.
3. **Rust owns all state.** The UI renders it and sends user intents.

## 2. System view

```mermaid
flowchart TB
  subgraph UI["Web UI: Svelte + chessground"]
    Board["Board + eval bar"]
    Lines["Best lines + move list"]
    Chat["Coach chat"]
  end

  subgraph Core["Rust core"]
    Session["Session: game tree, current position"]
    Sched["Analysis scheduler + cache"]
    Uci["UCI client"]
    Facts["Position facts"]
    Tools["MCP server: chess tools"]
    Agent["Coach: context, backend, line checker"]
  end

  Engine["Engine process<br/>Stockfish or other UCI"]
  CC["Claude Code process<br/>v1 backend, Pro subscription"]
  LLM["Cloud API or local model<br/>later backend"]

  Board -->|commands| Session
  Session -->|events| UI
  Chat <-->|messages, streamed text| Agent
  Session --> Sched
  Sched --> Uci
  Uci <-->|stdin / stdout| Engine
  Sched -->|throttled updates| Lines
  Agent <-->|prompt in, JSON stream out| CC
  CC <-->|MCP over localhost HTTP| Tools
  Agent -.-> LLM
  Tools --> Session
  Tools --> Sched
  Tools --> Facts
```

The MCP server sits inside the app process because it needs the live position and running analysis. A separate stdio server would need another channel back into the app.

## 3. Components

### Session
- Holds the game as a **tree** (main line plus variations), the selected node, and board orientation.
- Is the only place where moves are applied. The UI receives legal destinations and does not need its own rules library.
- Imports and exports FEN and PGN.

### UCI client and engine lifecycle
The client is a state machine: `Starting → Ready → Searching → Stopping → Ready`, with `Crashed` reachable from anywhere. Rules it must enforce:

- **Never send a new position during a search.** Send `stop`, wait for `bestmove`, then continue. Each search has an ID, so late output from an old position is dropped.
- **Validate every FEN and move first.** Stockfish 19 [terminates on invalid input](https://lichess.org/@/StockfishNews/blog/stockfish-19-is-here/Yp2gzpWK) rather than ignoring it.
- **Send the move history**, not only the FEN, so the engine can see repetitions.
- **Normalise scores to White's point of view** at this boundary. UCI reports them from the side to move, a classic source of flipped evaluation bars.
- **Read options from the engine's `uci` reply.** Not every engine supports `MultiPV` or `UCI_ShowWDL`.
- **Restart with backoff after a crash**, and stop after three quick failures instead of looping. Always end the child process on app exit.

### Analysis scheduler
There is **one engine process**, shared by two kinds of work:

| Job | Limit | Priority |
|---|---|---|
| Live analysis (bar and best lines) | Runs until the position changes | Low |
| Coach query ("what if I play Nxe5?") | About 1 second, configurable | High; pauses live analysis, which then resumes |

The bar freezes briefly during a coach query. In exchange there is no CPU contention on a laptop and only one hash table in memory. Results are cached by position, engine and settings. A second process can be added behind the same interface if the pause feels bad.

UI updates are throttled to roughly 10 per second.

### Position facts
Plain Rust functions that turn a position into statements the coach can rely on:

- material balance, hanging and under-defended pieces, pins, checks
- pawn structure: passed, isolated and doubled pawns; open files
- king safety: castling status, pawn shield, attackers near the king
- game phase, and the opening name from a bundled table

This is the most important module for coaching quality. An engine line says *what* is best but not *why*.

### Coach
Builds the context for each question, hands it to an LLM backend, and streams the answer to the chat. It has a timeout and a cancel button. Backends are described in section 5.

- **Pinned position.** Each question is bound to the position on the board when it was asked. If the user moves on mid-answer, the tools still answer for the original position.
- **Context up front.** FEN, recent moves, top lines and position facts are included with every question. Most answers then need no tool call, which helps smaller local models.
- **Player level.** A setting (beginner, club, advanced) changes vocabulary and depth.

## 4. MCP tools

| Tool | Returns |
|---|---|
| `get_position` | FEN, piece list, side to move, legal moves, recent moves, opening |
| `get_analysis` | Current evaluation, depth, win/draw/loss if available, top lines in SAN |
| `get_position_facts` | Output of the position facts module |
| `analyze_moves` | Evaluation and best reply after one or more candidate moves or a line |
| `get_threat` | What the opponent would play if the side to move passed (unavailable in check) |
| `get_game_review` | Moves so far with evaluation swings, to locate mistakes |
| `show_on_board` | Draws temporary arrows and highlights |

Principles:

- Tools return SAN and labelled values such as "+0.8, White is slightly better", not raw UCI output.
- An illegal move returns an error with the legal alternatives, so the model can correct itself.
- **No tool changes the game, picks an engine, or touches files.** `show_on_board` only affects an overlay.

**Transport.** The app serves the tools over Streamable HTTP on `127.0.0.1`, on a random free port. Each question gets its own short-lived token, which also tells the server which pinned position the tools should answer for. Requests without a valid token, or with an unexpected `Origin` or `Host` header, are rejected.

Step 2 builds all of these except `get_game_review` (step 8) and `show_on_board` (step 4). Opening names are not included yet.

Access for other MCP clients, such as Claude Desktop, is a later option and off by default.

## 5. LLM backends

All backends implement one Rust trait: take a question with its context, return a stream of events (text, tool call started, done, error).

| Backend | Who runs the tool loop | Paid by | When |
|---|---|---|---|
| **Claude Code** | Claude Code; our app is only its MCP server | The user's Claude plan | v1 |
| **API key** (Anthropic, OpenAI, others) | Our app, with rmcp as MCP client | Pay per use | Later |
| **Local model** (LM Studio, Ollama) | Our app, same code as API key | Free | Later |

### Claude Code backend
A Claude Pro plan does not include an API key, so the app cannot call the Claude API directly with it. Instead it starts the user's own `claude` program in non-interactive mode, once per question:

```text
claude -p
  --output-format stream-json --verbose --include-partial-messages
  --system-prompt <coach prompt>
  --mcp-config <temporary file: our URL and token> --strict-mcp-config
  --tools ""                      no built-in file or shell tools
  --allowedTools "mcp__chess"     only our chess tools
  --setting-sources ""            ignore the user's coding setup
  --disable-slash-commands        no skills or commands
  --max-turns 12                  limits rounds of tool calls
  --no-session-persistence        leaves nothing on disk
```

Tested with Claude Code 2.1.352 on 2026-12-27. For follow-up questions, the last three answered questions are sent along as text, each with its position. `--resume <session id>` would also work, but only with this backend, and it stores conversations on disk. Details that matter:

- **Check the first message before trusting the rest.** It names the source of an API key, the state of our tool server and all available tools. Claude answers even if the tools are unreachable, only without facts, so the backend stops instead.
- **Failed requests are labelled `"subtype": "success"`.** Only `is_error` tells the truth; the `error` field of the message before says what went wrong.

- **Sign-in stays with Claude Code.** The user installs it and logs in there. Our app never offers a Claude login and never reads or stores its credentials.
- **Remove `ANTHROPIC_API_KEY` from the child's environment**, so a stray key cannot cause API charges.
- **Do not use `--bare`.** It ignores the subscription login. Anthropic says it will become the default for `-p`, so that release needs watching.
- **Send the question through stdin** and run in an empty working directory.
- **Chat shares the plan's usage limits** with all other Claude use. The app shows a clear message when the limit is reached. Sending facts up front keeps tool rounds, and so usage, low.
- **Find the executable explicitly.** Desktop apps often do not see the terminal's `PATH`, so there is a setting for its location.

### What the subscription may be used for
Checked on 2026-12-27:

- `claude -p` [draws from subscription limits](https://support.claude.com/en/articles/15036540-use-the-claude-agent-sdk-with-your-claude-plan). A change to this was announced and paused in 2026, so it may come back.
- Plan limits [assume ordinary, individual use](https://code.claude.com/docs/en/legal-and-compliance). Third-party apps may not offer Claude.ai login or route requests through users' plan credentials. A user signing in to an unmodified Claude Code themselves is not restricted.

Running this for yourself fits those terms as we read them. **Before distributing the app with this backend, re-check them**, and have the API key backend ready, since that is what Anthropic recommends for products.

## 6. One question, end to end

```mermaid
sequenceDiagram
  actor U as User
  participant C as Coach
  participant L as Claude Code
  participant T as MCP tools
  participant S as Scheduler
  U->>C: Why not take the pawn on e5?
  C->>C: Pin position, attach analysis and facts
  C->>L: Question + context + MCP address
  L->>T: analyze_moves(["Nxe5"])
  T->>S: High-priority search, about 1 s
  S-->>T: -1.9, best reply Qd4
  T-->>L: Evaluation, line, resulting facts
  L-->>C: Streamed explanation
  C->>C: Check quoted lines are legal
  C-->>U: Explanation with clickable moves
```

## 7. Keeping the coach honest

This is the main product risk. An August 2026 study of LLM chess commentary ([arXiv 2608.04240](https://arxiv.org/abs/2608.04240)) found 22% of GPT-5.4's sub-claims wrong without tools, and over 40% for smaller open-weight models. Engine tools improved correctness substantially, but coverage of strategic and tactical ideas stayed limited. The facts module targets that second gap.

Safeguards:

1. Evaluations and lines must come from context or a tool result. The prompt tells the model to say when it does not know.
2. The model writes lines in a fixed markup. The app replays them from the position asked about: legal lines become clickable. Illegal ones, and moves wrongly called check or mate, are marked as unverified.
3. Each answer can show which tool results it used.
4. A set of 30 to 50 test positions with known key ideas is run whenever the prompt, tools or model changes.

These reduce errors but do not remove them. A legal line can still come with a wrong explanation.

## 8. Why this stack

| Option | For | Against | Verdict |
|---|---|---|---|
| **Rust + Tauri** | Strong for engine and streaming work; official MCP SDK; Lichess board | Some TypeScript is unavoidable | **Chosen** |
| Python + PySide6 | Fastest prototype; `python-chess` includes UCI; most mature LLM and MCP libraries | Bulkier, more fragile packaging; board widget is ours to build | Runner-up |
| C++ + Qt | Native, very fast | Little LLM and MCP library support; slowest to build | No |
| Java + JavaFX | Solid MCP SDK, familiar | Bundled runtime; ageing UI options; board is ours to build | No |
| Electron + TypeScript | One language, richest UI ecosystem | Ships a full browser; does not use your strengths | No |

If the goal were only to test whether the coaching idea works, Python would win. For an app to keep and distribute, Rust with Tauri is the better base.

**UI alternative:** React with `react-chessboard` (MIT) works too. It mainly makes sense if you already know React or want to leave the GPL.

### Versions checked on 2026-12-27

| Library | Version | Note |
|---|---|---|
| Tauri | 2.13.0 | Released 2026-11-28 |
| rmcp | 3.17.0 | Fast-moving, so pin it |
| shakmaty / pgn-reader | 0.31.0 / 0.29.0 | GPL-3.0-or-later |
| @lichess-org/chessground | 10.1.1 | GPL-3.0-or-later; the old `chessground` package name is outdated |
| genai | 0.7.7 | Not needed in v1; pre-1.0; confirm licence before adding |
| Stockfish | 19 | One binary per platform now detects CPU features |

### Licence
The repository is already GPL-3.0, which suits shakmaty and chessground. The consequence is that **a distributed app must stay open source under the GPL**. Going closed or MIT later would mean replacing both.

## 9. Security and privacy

- The LLM backend runs from Rust; the webview never sees credentials. Later API keys go in the OS keychain, not in config files.
- An engine is an arbitrary executable, so only the user can add one, through a file dialog.
- The operating system may block a downloaded engine (Gatekeeper on macOS, SmartScreen on Windows). The app explains how to allow it and does not bypass the check.
- With a cloud model, positions and chat text go to that provider. With a local model, nothing leaves the machine.
- LLM output is rendered as sanitised Markdown, and PGN comments are treated as untrusted text.

## 10. Platform independence

Rule: **platform-specific code lives in one small module (`platform`) in the app shell.** Everything else is portable Rust or web code.

| Topic | How it stays portable |
|---|---|
| Engine | The user picks the executable; common install locations are only suggestions |
| Child processes | Spawned directly, never through a shell. Told to quit on exit, then killed if they do not. If the app itself crashes, the engine's input closes, which makes it exit |
| Line endings and paths | UCI reader accepts `\n` and `\r\n`; paths use `PathBuf`, never string joining |
| Settings and data folders | Resolved by Tauri per platform |
| Webview | WebKit on macOS and Linux, Chromium-based on Windows. No browser-specific features; checked on all three |
| Shortcuts | Cmd or Ctrl chosen by Tauri |
| Packaging | `.dmg`, Windows installer, AppImage and `.deb`, built by CI on each system |

Signing certificates are needed only once the app is distributed. A mobile version is out of scope, because phones restrict running separate engine processes.

## 11. Repository layout

```text
crates/
  chess-core/   game tree, FEN/PGN, position facts
  uci/          engine process, protocol, scheduler
  coach/        MCP tools, LLM backends, prompts, line checker
  session/      the open game, its live analysis and the conversation with the coach
  cli/          `coach` command-line tool
src-tauri/      app shell: commands, events, settings, platform module
ui/             Svelte frontend
tests/          coaching test positions
```

The `crates/` do not depend on Tauri, so they can be tested from the command line. A scripted fake engine covers slow replies, crashes and stale output without needing Stockfish. A fake `claude` program does the same for the coach, so CI needs no account.

## 12. Build order

| Step | Result | Proves |
|---|---|---|
| 1 | UCI client and scheduler, used from a CLI; CI on three systems | Engine handling is robust and portable |
| 2 | MCP tools and Claude Code backend, used from the same CLI | **Explanations are actually useful** |
| 3 | Tauri app: board, bar, best lines, move list | Usable analyzer |
| 4 | Chat window, clickable lines, arrows | The full idea, v1 |
| 5 | Open and save games as PGN, with variations | Games outlive the app |
| 6 | Settings window for the engine's own options, such as threads and memory | Any engine can be tuned |
| 7 | Board themes: colours and piece sets | The app gets its own look |
| 8 | API key and local backends, game review | Extensions |

Coaching quality comes before the UI because it is the least certain part.

**Not in v1:** playing against the engine, online game import, databases, accounts, automatic engine download, chess variants.

## 13. Decisions made

| Question | Decision (2026-12-27) |
|---|---|
| Is GPL acceptable long term? | Yes |
| Which LLM first? | Claude, through the owner's Pro subscription. Local models later, as the current machine cannot run them |
| Which platforms? | macOS first in development, but as platform-independent as possible |
