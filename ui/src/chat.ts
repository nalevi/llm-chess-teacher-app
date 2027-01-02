import type { LookUp, PartView } from "./view";

const TOOLS: Record<string, string> = {
  get_position: "the position",
  get_analysis: "the best lines",
  get_position_facts: "the facts about the board",
  get_threat: "the opponent's threat",
};

/** What the coach does right now, in words. */
export function progress(lookups: LookUp[], writing: boolean): string {
  if (writing) return "Writing…";
  const last = lookups.at(-1);
  if (!last) return "Thinking…";
  const what = last.lines.join("; ") || (TOOLS[last.tool] ?? "the position");
  return `Checking ${what}…`;
}

/** Messages from Rust can start in lower case. */
export function sentence(message: string): string {
  return message.charAt(0).toUpperCase() + message.slice(1);
}

/**
 * For each part, how many of its moves only repeat the line before it. Lines
 * start at the position of the question, so they often have the same beginning.
 * The last move always counts as new.
 */
export function repeatedMoves(answer: PartView[]): number[] {
  let before: string[] = [];
  return answer.map((part) => {
    if (part.kind !== "line") return 0;
    const moves = part.moves.map((m) => m.uci);
    const different = moves.findIndex((m, i) => m !== before[i]);
    before = moves;
    return Math.min(different < 0 ? moves.length : different, moves.length - 1);
  });
}
