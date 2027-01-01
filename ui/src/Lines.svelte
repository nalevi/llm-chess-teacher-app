<script lang="ts">
  import type { View } from "./view";

  let { analysis }: { analysis: View["analysis"] } = $props();
</script>

<section aria-label="Best lines">
  <h2>Best lines {#if analysis}<span>depth {analysis.depth}</span>{/if}</h2>
  <ol>
    {#each analysis?.lines ?? [] as line, i (i)}
      <li><strong>{line.score}</strong> <span>{line.moves}</span></li>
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
  ol {
    min-height: 13em;
    margin: 0;
    padding: 0;
    list-style: none;
  }
  li {
    display: grid;
    grid-template-columns: 4.2em minmax(0, 1fr);
    padding: 7px 0;
    border-top: 1px solid var(--line);
    font-variant-numeric: tabular-nums;
  }
  /* Always two rows, so that the list keeps still while the engine thinks. */
  li span {
    display: -webkit-box;
    height: 2.9em;
    overflow: hidden;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    line-clamp: 2;
  }
</style>
