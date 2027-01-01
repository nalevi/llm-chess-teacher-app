<script lang="ts">
  import type { View } from "./view";

  interface Props {
    analysis: View["analysis"];
    /** Changes with the position. */
    position: string;
    /** How many lines to keep room for. */
    count: number;
    /** Plays the line up to the move that was clicked. */
    onplay: (moves: string[]) => void;
  }
  let { analysis, position, count, onplay }: Props = $props();

  // The engine often changes the order of its lines. They must not move away
  // under the mouse, so they stay as they are while it points at them.
  let held = $state.raw<{ analysis: View["analysis"]; position: string } | null>(null);
  let paused = $derived(held?.position === position);
  let shown = $derived(paused ? held!.analysis : analysis);

  function hold() {
    if (!paused && analysis) held = { analysis, position };
  }
</script>

<section aria-label="Best lines">
  <h2>Best lines {#if shown}<span>depth {shown.depth}{paused ? ", paused" : ""}</span>{/if}</h2>
  <ol style:--count={count} onpointermove={hold} onpointerleave={() => (held = null)}>
    {#each shown?.lines ?? [] as line, i (i)}
      <li>
        <strong>{line.score}</strong>
        <span>
          {#each line.moves as move, j (j)}
            <!-- Tab stops once per line; the rest of it can be out of sight. -->
            <button
              tabindex={j === 0 ? 0 : -1}
              onclick={() => onplay(line.moves.slice(0, j + 1).map((m) => m.uci))}
              >{move.text.replace(" ", "\u00a0")}</button
            >{" "}
          {/each}
        </span>
      </li>
    {/each}
  </ol>
</section>

<style>
  h2 {
    margin: 0 0 8px;
    font-size: 15px;
  }
  h2 span {
    color: var(--soft);
    font-weight: 400;
  }
  /* Room for all lines, each with two rows, so that the window keeps still while
     the engine thinks. */
  ol {
    min-height: calc(var(--count) * (2.9em + 13px));
    margin: 0;
    padding: 0;
    list-style: none;
  }
  li {
    display: grid;
    grid-template-columns: 4.2em minmax(0, 1fr);
    padding: 6px 0;
    border-top: 1px solid var(--line);
    font-variant-numeric: tabular-nums;
  }
  li span {
    display: -webkit-box;
    height: 2.9em;
    overflow: hidden;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    line-clamp: 2;
  }
  button {
    display: inline;
    padding: 0 1px;
    border: 0;
    border-radius: 3px;
  }
  button:hover {
    background: var(--hover);
  }
</style>
