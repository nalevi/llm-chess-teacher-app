<script lang="ts">
  import type { Api } from "@lichess-org/chessground/api";
  import type { Config } from "@lichess-org/chessground/config";
  import { Chessground } from "@lichess-org/chessground";
  import type { Key } from "@lichess-org/chessground/types";
  import { untrack } from "svelte";
  import { destinations, isPromotion } from "./moves";
  import type { Color, GameView, Place } from "./view";

  interface Props {
    game: GameView;
    orientation: Color;
    /** The engine's best move in UCI, shown as an arrow. */
    best: string | undefined;
    /** Resolves to false if the move was refused. */
    onplay: (at: Place, uci: string) => Promise<boolean>;
  }
  let { game, orientation, best, onplay }: Props = $props();

  const PIECES = [
    ["q", "queen", "Queen"],
    ["r", "rook", "Rook"],
    ["b", "bishop", "Bishop"],
    ["n", "knight", "Knight"],
  ] as const;

  let board: Api | undefined;
  /** The move that waits for a choice of piece. */
  let promoting = $state<{ at: Place; squares: string } | null>(null);
  // A choice for a position that is gone makes no sense.
  let choosing = $derived(promoting !== null && name(promoting.at) === name(game.at));

  function name({ game, node }: Place): string {
    return `${game}/${node}`;
  }

  function config(): Config {
    return {
      fen: game.fen,
      orientation,
      turnColor: game.turn,
      check: game.check,
      lastMove: (game.last_move ?? []) as Key[],
      movable: {
        free: false,
        color: game.turn,
        dests: destinations(game.moves) as Map<Key, Key[]>,
        events: { after: moved },
      },
    };
  }

  function moved(from: string, to: string) {
    if (isPromotion(game.moves, from, to)) {
      promoting = { at: game.at, squares: from + to };
    } else {
      void send(game.at, from + to);
    }
  }

  async function send(at: Place, uci: string) {
    promoting = null;
    // The board has already moved the piece; put it back if that was wrong.
    if (!(await onplay(at, uci))) board?.set(config());
  }

  function cancel() {
    promoting = null;
    board?.set(config());
  }

  function attach(element: HTMLElement) {
    board = untrack(() =>
      Chessground(element, { ...config(), premovable: { enabled: false } }),
    );
    return () => {
      board?.destroy();
      board = undefined;
    };
  }

  // Analysis arrives ten times a second. Only a new position or orientation may
  // touch the board, or a selected or dragged piece would be let go. Hence
  // `untrack`, here and above.
  let shown = $derived(`${name(game.at)} ${orientation}`);
  $effect(() => {
    void shown;
    untrack(() => {
      // A piece selected in the position before means nothing now.
      board?.selectSquare(null);
      board?.set(config());
    });
  });

  // On its own, because it changes while the position stays.
  $effect(() => {
    const arrow = best && { orig: best.slice(0, 2) as Key, dest: best.slice(2, 4) as Key };
    board?.setAutoShapes(arrow ? [{ ...arrow, brush: "paleBlue" }] : []);
  });
</script>

<svelte:window onkeydown={(e) => choosing && e.key === "Escape" && cancel()} />

<div class="frame">
  <div class="board" {@attach attach}></div>
  {#if choosing}
    <div class="choice" role="dialog" aria-label="Promote the pawn to">
      {#each PIECES as [letter, role, name] (letter)}
        <button onclick={() => promoting && send(promoting.at, promoting.squares + letter)} aria-label={name}>
          <span class="cg-wrap"><piece class="{role} {game.turn}"></piece></span>
        </button>
      {/each}
      <button class="cancel" onclick={cancel}>Cancel</button>
    </div>
  {/if}
</div>

<style>
  .frame {
    position: relative;
    aspect-ratio: 1;
  }
  .board {
    width: 100%;
    height: 100%;
  }
  .choice {
    position: absolute;
    inset: 0;
    z-index: 200;
    display: flex;
    flex-wrap: wrap;
    align-content: center;
    justify-content: center;
    gap: 8px;
    background: rgb(20 20 18 / 0.6);
  }
  .choice button {
    width: 19%;
    aspect-ratio: 1;
    padding: 0;
    background: #f0d9b5;
  }
  .choice .cancel {
    width: 100%;
    max-width: 82%;
    aspect-ratio: auto;
    color: #1d1d1a;
  }
  .choice .cg-wrap {
    display: block;
    width: 100%;
    height: 100%;
  }
  .choice piece {
    position: static;
    display: block;
    width: 100%;
    height: 100%;
  }
</style>
