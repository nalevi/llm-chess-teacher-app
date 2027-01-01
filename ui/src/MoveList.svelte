<script lang="ts">
  import { arrange, type Item } from "./move-list";
  import type { TreeMove } from "./view";

  interface Props {
    moves: TreeMove[];
    /** The position shown on the board. */
    current: number;
    onselect: (id: number) => void;
  }
  let { moves, current, onselect }: Props = $props();

  let items = $derived(arrange(moves));
  let list: HTMLElement;

  $effect(() => {
    list.querySelector(`[data-id="${current}"]`)?.scrollIntoView?.({ block: "nearest" });
  });
</script>

{#snippet line(items: Item[])}
  {#each items as item (`${item.kind} ${item.id}`)}
    {#if item.kind === "move"}
      <!-- Arrow keys walk through the game, so Tab needs to stop here only once. -->
      <button
        data-id={item.id}
        tabindex={item.id === current ? 0 : -1}
        aria-current={item.id === current ? "true" : undefined}
        onclick={() => onselect(item.id)}>{item.text}</button
      >{" "}
    {:else}
      <div class="variation">{@render line(item.items)}</div>
    {/if}
  {/each}
{/snippet}

<section aria-label="Moves" bind:this={list}>
  {#if items.length > 0}
    {@render line(items)}
  {:else}
    <p>Play a move on the board, or click one in the best lines.</p>
  {/if}
</section>

<style>
  section {
    flex: 1 1 120px;
    min-height: 90px;
    padding: 8px 6px;
    overflow-y: auto;
    border: 1px solid var(--line);
    border-radius: 5px;
  }
  button {
    padding: 1px 5px;
    border: 0;
    border-radius: 3px;
  }
  button:hover {
    background: var(--hover);
  }
  button[aria-current] {
    background: var(--ink);
    color: var(--bg);
  }
  .variation {
    margin: 2px 0 2px 8px;
    padding-left: 6px;
    border-left: 2px solid var(--line);
    color: var(--soft);
    font-size: 14px;
  }
  p {
    margin: 0;
    padding: 0 5px;
    color: var(--soft);
  }
</style>
