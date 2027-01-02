<script lang="ts">
  import { untrack } from "svelte";
  import type { Settings } from "./view";

  interface Props {
    settings: Settings;
    /** Resolves to the chosen program, or to null if nothing was chosen. */
    onchoose: () => Promise<string | null>;
    /** Resolves to what went wrong, or to "". */
    onsave: (settings: Settings) => Promise<string>;
    onclose: () => void;
  }
  let { settings, onchoose, onsave, onclose }: Props = $props();

  let engine = $state(untrack(() => settings.engine ?? ""));
  let lines = $state(untrack(() => settings.lines));
  let problem = $state("");

  function open(dialog: HTMLDialogElement) {
    dialog.showModal();
  }

  async function choose() {
    try {
      engine = (await onchoose()) ?? engine;
      problem = "";
    } catch (error) {
      problem = String(error);
    }
  }

  async function save(event: SubmitEvent) {
    event.preventDefault();
    problem = await onsave({ ...settings, engine: engine || null, lines });
    if (!problem) onclose();
  }
</script>

<dialog {@attach open} {onclose} aria-labelledby="settings">
  <form onsubmit={save}>
    <h2 id="settings">Settings</h2>
    <label>
      Engine, or empty to find Stockfish by itself
      <span class="row">
        <input bind:value={engine} spellcheck="false" autocomplete="off" />
        <button type="button" onclick={choose}>Choose…</button>
      </span>
    </label>
    <label>
      Number of best lines
      <select bind:value={lines}>
        {#each [1, 2, 3, 4, 5] as n (n)}<option value={n}>{n}</option>{/each}
      </select>
    </label>
    {#if problem}<p class="problem" role="alert">{problem}</p>{/if}
    <div class="actions">
      <button type="button" onclick={onclose}>Cancel</button>
      <button type="submit" class="main">Save</button>
    </div>
  </form>
</dialog>

<style>
  .row {
    display: flex;
    gap: 8px;
  }
  select {
    align-self: start;
    min-width: 5em;
  }
</style>
