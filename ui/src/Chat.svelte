<script lang="ts">
  import { progress, repeatedMoves, sentence } from "./chat";
  import type { ChatView, Place } from "./view";

  interface Props {
    chat: ChatView;
    /** The position on the board. */
    at: Place;
    /** Resolves to why the question was not asked, or to "". */
    onask: (question: string) => Promise<string>;
    onstop: () => void;
    /** Shows the position a question was about. */
    ongo: (to: Place) => void;
    /** Plays a line of an answer up to the move that was clicked. */
    onplay: (from: Place, moves: string[]) => void;
    onhide: () => void;
    /** Keeps what was typed while it is out of sight. */
    hidden: boolean;
  }
  let { chat, at, onask, onstop, ongo, onplay, onhide, hidden }: Props = $props();

  let question = $state("");
  let problem = $state("");
  let sending = $state(false);
  let last = $derived(chat.entries.at(-1));
  let answering = $derived(last?.state.state === "answering");
  let busy = $derived(sending || answering);

  let list: HTMLElement;
  let field: HTMLTextAreaElement;
  /** Whether to follow the answer. Not if the player has scrolled up to read. */
  let following = true;

  $effect(() => {
    void chat;
    if (!following || hidden) return;
    // A short answer is shown whole. A longer one stops at its question, so that
    // the player can read from the beginning while the rest arrives.
    const question = list.querySelector("article:last-of-type");
    if (!question) return;
    const top = question.getBoundingClientRect().top - list.getBoundingClientRect().top;
    list.scrollTop += Math.max(0, Math.min(top, list.scrollHeight));
  });

  const isHere = (place: Place) => place.game === at.game && place.node === at.node;

  function onscroll() {
    following = list.scrollHeight - list.scrollTop - list.clientHeight < 40;
  }

  async function ask() {
    if (busy || !question.trim()) return;
    const asked = question;
    sending = true;
    following = true;
    problem = await onask(asked);
    sending = false;
    // Something else may have been typed in the meantime.
    if (!problem && question === asked) question = "";
  }

  function onkeydown(event: KeyboardEvent) {
    // While a character is being composed, Enter belongs to the input method.
    // WebKit reports the end of that too early, but marks the key with 229.
    const composing = event.isComposing || event.keyCode === 229;
    if (event.key === "Enter" && !event.shiftKey && !composing) {
      event.preventDefault();
      void ask();
    }
  }

  function stop() {
    onstop();
    // The button goes away.
    field.focus();
  }
</script>

<section aria-labelledby="coach" {hidden}>
  <div class="head">
    <h2 id="coach">Coach</h2>
    <button onclick={onhide}>Hide</button>
  </div>
  <div class="entries" bind:this={list} {onscroll}>
    {#each chat.entries as entry (entry.id)}
      {const repeated = $derived(repeatedMoves(entry.answer))}
      <article>
        <button
          class="place"
          aria-current={isHere(entry.at) ? "true" : undefined}
          title="Show this position"
          onclick={() => ongo(entry.at)}
          >{entry.after ? `After ${entry.after.replace(" ", "\u00a0")}` : "At the start"}</button
        >
        <p class="question">{entry.question}</p>
        {#if entry.answer.length > 0}
          <!-- Line breaks are shown, so there must be none between the parts.
               Tab stops once per line, at the move that plays all of it; the arrow
               keys then walk through it. -->
          <p class="answer">{#each entry.answer as part, i (i)}{#if part.kind === "text"}{part.text}{:else if part.kind === "line"}<span class="line"
                >{#each part.moves as move, j (j)}{j ? " " : ""}<button
                    tabindex={j === part.moves.length - 1 ? 0 : -1}
                    class={{ repeated: j < repeated[i]! }}
                    onclick={() => onplay(entry.at, part.moves.slice(0, j + 1).map((m) => m.uci))}
                    >{move.text.replace(" ", "\u00a0")}</button
                  >{/each}</span
              >{:else}<span class="wrong"><s>{part.text}</s> ({part.problem})</span>{/if}{/each}</p>
        {/if}
        {#if entry.state.state === "answering"}
          <p class="note" role="status">{progress(entry.lookups, entry.answer.length > 0)}</p>
        {:else if entry.state.state === "stopped"}
          <p class="note">Stopped</p>
        {:else if entry.state.state === "failed"}
          <p class="problem" role="alert">{sentence(entry.state.message)}</p>
        {/if}
      </article>
    {:else}
      <p class="note">
        Ask about the position on the board. Click the moves in an answer to play them.
        Each question counts towards the limits of your Claude plan.
      </p>
    {/each}
  </div>
  <form
    onsubmit={(event) => {
      event.preventDefault();
      void ask();
    }}
  >
    {#if problem}<p class="problem" role="alert">{sentence(problem)}</p>{/if}
    <textarea
      bind:this={field}
      bind:value={question}
      {onkeydown}
      rows="3"
      maxlength="2000"
      aria-label="Question about the position on the board"
      placeholder="What is the plan here?"
    ></textarea>
    <div class="actions">
      {#if answering}<button type="button" onclick={stop}>Stop</button>{/if}
      <button type="submit" class="main" disabled={busy || !question.trim()}>Ask</button>
    </div>
  </form>
</section>

<style>
  section {
    display: flex;
    flex-direction: column;
    gap: 12px;
    min-width: 0;
    min-height: 0;
    padding-left: 20px;
    border-left: 1px solid var(--line);
  }
  section[hidden] {
    display: none;
  }
  .head {
    display: flex;
    gap: 10px;
    align-items: center;
    justify-content: space-between;
  }
  h2 {
    margin: 0;
    font-size: 20px;
    line-height: 1.2;
  }
  .entries {
    flex: 1;
    min-height: 0;
    padding-right: 8px;
    overflow-y: auto;
  }
  article {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 12px 0;
    border-top: 1px solid var(--line);
  }
  article:first-child {
    padding-top: 0;
    border-top: 0;
  }
  .place {
    align-self: start;
    padding: 1px 7px;
    color: var(--soft);
    font-size: 13px;
  }
  .place[aria-current] {
    border-color: var(--ink);
    color: var(--ink);
  }
  .question {
    font-weight: 600;
    white-space: pre-wrap;
  }
  .answer {
    white-space: pre-wrap;
  }
  .line button {
    display: inline;
    padding: 0 2px;
    border: 0;
    border-radius: 3px;
    background: var(--hover);
    font-weight: 600;
  }
  .line button:hover {
    background: var(--ink);
    color: var(--bg);
  }
  .line .repeated {
    color: var(--soft);
    font-weight: 400;
  }
  .wrong,
  .note {
    color: var(--soft);
  }
  form {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .actions {
    display: flex;
    gap: 10px;
  }
  /* Apart from Stop, so that a double click does not do both. */
  .actions .main {
    margin-left: auto;
  }
  @media (max-width: 960px) {
    section {
      height: min(70vh, 600px);
      padding-left: 0;
      border-left: 0;
    }
  }
</style>
