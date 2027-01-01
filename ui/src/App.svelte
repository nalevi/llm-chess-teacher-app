<script lang="ts">
  import { invoke, type InvokeArgs } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { onMount } from "svelte";
  import Board from "./Board.svelte";
  import EvalBar from "./EvalBar.svelte";
  import Lines from "./Lines.svelte";
  import MoveList from "./MoveList.svelte";
  import NewGame from "./NewGame.svelte";
  import SettingsDialog from "./SettingsDialog.svelte";
  import { engineStatus, gameStatus, stepFor } from "./moves";
  import type { Color, Place, Settings, Step, View } from "./view";

  let view = $state.raw<View | null>(null);
  let orientation = $state<Color>("white");
  let problem = $state("");
  let startingGame = $state(false);
  /** The settings being changed, while that dialog is open. */
  let settings = $state.raw<Settings | null>(null);
  let game = $derived(view?.game);
  // Without an engine, the value of some earlier position would stay.
  let share = $derived(view?.white_share ?? (view?.engine.state === "failed" ? 0.5 : null));
  let engineTrouble = $derived(["restarting", "failed"].includes(view?.engine.state ?? ""));

  onMount(() => {
    const listening = listen<View>("view", (event) => (view = event.payload));
    listening
      .then(() => invoke<View>("view"))
      // An event that came first is newer.
      .then((first) => (view ??= first))
      .catch((error) => (problem = String(error)));
    return () => void listening.then((stop) => stop());
  });

  /** Resolves to what went wrong, or to "". */
  async function attempt(command: string, args?: InvokeArgs): Promise<string> {
    try {
      await invoke(command, args);
      return "";
    } catch (error) {
      return String(error);
    }
  }

  /** Like `attempt`, but shows the problem in the window. */
  async function run(command: string, args?: InvokeArgs): Promise<boolean> {
    problem = await attempt(command, args);
    return !problem;
  }

  const play = (at: Place, ...moves: string[]) => run("play", { at, moves });
  const step = (step: Step) => void run("step", { step });

  function onkeydown(event: KeyboardEvent) {
    const wanted = stepFor(event);
    if (wanted && !startingGame && !settings) {
      event.preventDefault();
      step(wanted);
    }
  }

  async function openSettings() {
    try {
      settings = await invoke<Settings>("settings");
    } catch (error) {
      problem = String(error);
    }
  }
</script>

<svelte:window {onkeydown} />

{#if view && game}
  <main>
    <div class="play">
      <EvalBar share={share} score={view.analysis?.lines[0]?.score ?? ""} {orientation} />
      <Board
        {game}
        {orientation}
        best={view.analysis?.lines[0]?.moves[0]?.uci}
        onplay={play}
      />
    </div>
    <aside>
      <div class="row">
        <h1 aria-live="polite">{gameStatus(game)}</h1>
        <button onclick={() => (orientation = orientation === "white" ? "black" : "white")}>
          Flip board
        </button>
      </div>
      {#if problem}<p class="problem" role="alert">{problem}</p>{/if}
      <Lines
        analysis={view.analysis}
        position="{game.at.game}/{game.at.node}"
        count={view.line_count}
        onplay={(moves) => play(game.at, ...moves)}
      />
      <MoveList
        moves={game.tree}
        current={game.at.node}
        onselect={(node) => run("go_to", { to: { game: game.at.game, node } })}
      />
      <div class="steps">
        <button onclick={() => step("start")} aria-label="To the start" title="To the start (↑)">«</button>
        <button onclick={() => step("back")} aria-label="Back" title="Back (←)">‹</button>
        <button onclick={() => step("forward")} aria-label="Forward" title="Forward (→)">›</button>
        <button onclick={() => step("end")} aria-label="To the end" title="To the end (↓)">»</button>
      </div>
      <label>
        Position (FEN)
        <input readonly value={game.fen} onfocus={(e) => e.currentTarget.select()} />
      </label>
      <div class="row">
        <p class={["engine", engineTrouble && "problem"]}>{engineStatus(view.engine)}</p>
        {#if view.engine.state === "failed"}
          <button onclick={() => run("restart_engine")}>Restart engine</button>
        {/if}
      </div>
      <div class="row">
        <button onclick={() => (startingGame = true)}>New game</button>
        <button onclick={openSettings}>Settings</button>
      </div>
    </aside>
  </main>
  {#if startingGame}
    <NewGame
      replaces={game.tree.length > 0}
      onstart={(fen) => attempt("new_game", { fen })}
      onclose={() => (startingGame = false)}
    />
  {/if}
  {#if settings}
    <SettingsDialog
      {settings}
      onchoose={() => invoke<string | null>("choose_engine")}
      onsave={(settings) => attempt("change_settings", { settings })}
      onclose={() => (settings = null)}
    />
  {/if}
{:else if problem}
  <p class="problem" role="alert">{problem}</p>
{/if}

<style>
  main {
    display: grid;
    grid-template-columns: auto minmax(240px, 1fr);
    gap: 24px;
    max-width: 1400px;
    height: 100%;
    padding: 20px;
  }
  .play {
    /* As large as the window allows, with room for the lines. */
    --board: min(100vh - 40px, 100vw - 340px);
    display: grid;
    grid-template-columns: auto var(--board);
    gap: 8px;
    align-self: start;
  }
  aside {
    display: flex;
    flex-direction: column;
    gap: 12px;
    min-width: 0;
    min-height: 0;
    overflow-y: auto;
  }
  aside > :global(*) {
    flex-shrink: 0;
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
    align-items: center;
    justify-content: space-between;
  }
  .steps {
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    gap: 8px;
  }
  .steps button {
    padding: 2px;
    font-size: 20px;
    line-height: 1.3;
  }
  h1 {
    margin: 0;
    font-size: 20px;
    line-height: 1.2;
  }
  .engine {
    color: var(--soft);
  }
  .engine.problem {
    color: var(--problem);
  }
  @media (max-width: 720px) {
    main {
      grid-template-columns: minmax(0, 1fr);
      height: auto;
    }
    .play {
      --board: calc(100vw - 70px);
    }
  }
</style>
