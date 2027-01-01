import type { TreeMove } from "./view";

export type Item =
  | { kind: "move"; id: number; text: string }
  /** Other moves in place of the move before. */
  | { kind: "variation"; id: number; items: Item[] };

/**
 * Puts a game in reading order: the line itself, with the variations right after
 * the move they replace. Move numbers appear where a reader needs them.
 */
export function arrange(moves: TreeMove[]): Item[] {
  const byId = new Map(moves.map((m) => [m.id, m]));
  const first = moves.filter((m) => !byId.has(m.parent)).map((m) => m.id);

  function follow(next: number[], items: Item[] = []): Item[] {
    let numbered = items.length === 0;
    while (next.length > 0) {
      const [main, ...others] = next.map((id) => byId.get(id)!);
      items.push(item(main!, numbered));
      for (const other of others) {
        const variation = follow(other.children, [item(other, true)]);
        items.push({ kind: "variation", id: other.id, items: variation });
      }
      numbered = others.length > 0;
      next = main!.children;
    }
    return items;
  }
  return follow(first);
}

function item({ id, san, number, side }: TreeMove, numbered: boolean): Item {
  const prefix = side === "white" ? `${number}.\u00a0` : numbered ? `${number}...\u00a0` : "";
  return { kind: "move", id, text: prefix + san };
}
