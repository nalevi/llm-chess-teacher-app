import { vi } from "vitest";
import type { Color, GameView, Place } from "./view";

/** Properties for a board in tests, which can be changed from outside. */
export function boardProps(game: GameView) {
  const props = $state({
    game,
    orientation: "white" as Color,
    best: undefined as string | undefined,
    onplay: vi.fn(async (_at: Place, _uci: string) => true),
  });
  return props;
}
