import { vi } from "vitest";
import type { Color, GameView } from "./view";

/** Properties for a board in tests, which can be changed from outside. */
export function boardProps(game: GameView) {
  const props = $state({
    game,
    orientation: "white" as Color,
    onplay: vi.fn(async (_at: number, _uci: string) => true),
  });
  return props;
}
