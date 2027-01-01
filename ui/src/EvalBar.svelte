<script lang="ts">
  import type { Color } from "./view";

  interface Props {
    /** White's share from 0 to 1, or null while unknown. */
    share: number | null;
    score: string;
    orientation: Color;
  }
  let { share, score, orientation }: Props = $props();

  // Keeps the last value until the next one is known, so the bar does not jump
  // to the middle after every move.
  let last = 0.5;
  let shown = $derived.by(() => (last = share ?? last));
</script>

<div
  class={["bar", orientation === "black" && "flipped"]}
  role="img"
  aria-label={score ? `Evaluation ${score}` : "No evaluation"}
>
  <div class="white" style:height="{shown * 100}%"></div>
</div>

<style>
  .bar {
    display: flex;
    flex-direction: column;
    justify-content: flex-end;
    width: 22px;
    overflow: hidden;
    border-radius: 3px;
    background: #3a3935;
    box-shadow: 0 0 0 1px var(--line);
  }
  .bar.flipped {
    justify-content: flex-start;
  }
  .white {
    background: #f6f4ee;
    transition: height 0.3s ease-out;
  }
  @media (prefers-reduced-motion: reduce) {
    .white {
      transition: none;
    }
  }
</style>
