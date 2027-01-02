<script lang="ts">
  interface Props {
    /** Whether there are moves or answers that would be lost. */
    replaces: boolean;
    /** Resolves to what is wrong with the position, or to "". */
    onstart: (fen: string) => Promise<string>;
    onclose: () => void;
  }
  let { replaces, onstart, onclose }: Props = $props();

  let fen = $state("");
  let problem = $state("");

  function open(dialog: HTMLDialogElement) {
    dialog.showModal();
  }

  async function start(event: SubmitEvent) {
    event.preventDefault();
    problem = await onstart(fen);
    if (!problem) onclose();
  }
</script>

<dialog {@attach open} {onclose} aria-labelledby="new-game">
  <form onsubmit={start}>
    <h2 id="new-game">New game</h2>
    <label>
      Position in FEN, or empty for the usual start
      <input bind:value={fen} spellcheck="false" autocomplete="off" />
    </label>
    {#if problem}<p class="problem" role="alert">{problem}</p>{/if}
    {#if replaces}<p>The moves of the current game and the chat about it will be lost.</p>{/if}
    <div class="actions">
      <button type="button" onclick={onclose}>Cancel</button>
      <button type="submit" class="main">Start</button>
    </div>
  </form>
</dialog>
