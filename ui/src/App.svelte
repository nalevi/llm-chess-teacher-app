<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { onMount } from "svelte";
  import Board from "./Board.svelte";
  import EvalBar from "./EvalBar.svelte";
  import Lines from "./Lines.svelte";
  import { engineStatus, gameStatus } from "./moves";
  import type { Color, View } from "./view";

  let view = $state.raw<View | null>(null);
  let orientation = $state<Color>("white");
  let problem = $state("");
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

  async function play(at: number, uci: string): Promise<boolean> {
    try {
      await invoke("play", { at, uci });
      problem = "";
      return true;
    } catch (error) {
      problem = String(error);
      return false;
    }
  }
</script>

{#if view}
  <main>
    <div class="play">
      <EvalBar share={view.white_share} score={view.analysis?.lines[0]?.score ?? ""} {orientation} />
      <Board game={view.game} {orientation} onplay={play} />
    </div>
    <aside>
      <div class="head">
        <h1 aria-live="polite">{gameStatus(view.game)}</h1>
        <button onclick={() => (orientation = orientation === "white" ? "black" : "white")}>
          Flip board
        </button>
      </div>
      {#if problem}<p class="problem" role="alert">{problem}</p>{/if}
      <Lines analysis={view.analysis} />
      <p class={["engine", engineTrouble && "problem"]}>
        {engineStatus(view.engine)}
      </p>
    </aside>
  </main>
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
    gap: 18px;
    min-width: 0;
  }
  .head {
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
    align-items: center;
    justify-content: space-between;
  }
  h1 {
    margin: 0;
    font-size: 20px;
    line-height: 1.2;
  }
  p {
    margin: 0;
    overflow-wrap: anywhere;
  }
  .engine {
    color: var(--soft);
  }
  .problem {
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
