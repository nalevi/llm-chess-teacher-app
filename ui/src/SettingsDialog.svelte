<script lang="ts">
  import { untrack } from "svelte";
  import type { Settings } from "./view";

  interface Props {
    settings: Settings;
    /** Resolves to the chosen program, or to null if nothing was chosen. */
    onchoose: (title: string) => Promise<string | null>;
    /** Resolves to what went wrong, or to "". */
    onsave: (settings: Settings) => Promise<string>;
    onclose: () => void;
  }
  let { settings, onchoose, onsave, onclose }: Props = $props();

  let engine = $state(untrack(() => settings.engine ?? ""));
  let lines = $state(untrack(() => settings.lines));
  let claude = $state(untrack(() => settings.claude ?? ""));
  let level = $state(untrack(() => settings.level));
  let problem = $state("");

  function open(dialog: HTMLDialogElement) {
    dialog.showModal();
  }

  /** Resolves to the program to use from now on. */
  async function choose(title: string, current: string): Promise<string> {
    try {
      const chosen = await onchoose(title);
      problem = "";
      return chosen ?? current;
    } catch (error) {
      problem = String(error);
      return current;
    }
  }

  async function save(event: SubmitEvent) {
    event.preventDefault();
    problem = await onsave({ engine: engine || null, lines, claude: claude || null, level });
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
        <button type="button" onclick={async () => (engine = await choose("Choose a chess engine", engine))}>Choose…</button>
      </span>
    </label>
    <label>
      Number of best lines
      <select bind:value={lines}>
        {#each [1, 2, 3, 4, 5] as n (n)}<option value={n}>{n}</option>{/each}
      </select>
    </label>
    <label>
      The coach explains for
      <select bind:value={level}>
        <option value="beginner">Beginners</option>
        <option value="club">Club players</option>
        <option value="advanced">Advanced players</option>
      </select>
    </label>
    <label>
      Claude Code, or empty to find it by itself
      <span class="row">
        <input bind:value={claude} spellcheck="false" autocomplete="off" />
        <button type="button" onclick={async () => (claude = await choose("Choose Claude Code", claude))}>Choose…</button>
      </span>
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
