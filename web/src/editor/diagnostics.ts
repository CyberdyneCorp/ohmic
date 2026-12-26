/**
 * Messages of the simulator at their places in the texts. The simulator reads a
 * copy of the text, so places move with everything that is typed since.
 */

import { ChangeSet, type Text } from "@codemirror/state";
import type { Diagnostic } from "../contracts";

export interface Range {
  from: number;
  to: number;
}

/** The range to underline: inside the text, and never empty if that is possible. */
export function visibleRange(doc: Text, { from, to }: Range): Range {
  const start = clamp(from, 0, doc.length);
  const end = clamp(to, start, doc.length);
  if (end > start) return { from: start, to: end };
  const line = doc.lineAt(start);
  if (start < line.to) return { from: start, to: start + 1 };
  return { from: Math.max(line.from, start - 1), to: start };
}

const clamp = (value: number, low: number, high: number) => Math.min(Math.max(value, low), high);

/** What was typed in each file since a copy was taken. `null` is the netlist. */
export class Edits {
  readonly #changes = new Map<string | null, ChangeSet>();

  /** Starts again: the simulator got the present texts. */
  clear(): void {
    this.#changes.clear();
  }

  add(file: string | null, changes: ChangeSet): void {
    this.#changes.set(file, this.#changes.get(file)?.compose(changes) ?? changes);
  }

  /** Moves a message to where its text is now, or drops it with its text. */
  move(diagnostic: Diagnostic): Diagnostic | null {
    const { place } = diagnostic;
    const changes = place && this.#changes.get(place.file);
    if (!place || !changes) return diagnostic;
    const from = changes.mapPos(clamp(place.from, 0, changes.length), 1);
    const to = changes.mapPos(clamp(place.to, 0, changes.length), -1);
    if (place.to > place.from && to <= from) return null;
    return { ...diagnostic, place: { ...place, from, to: Math.max(from, to) } };
  }
}

/** Both lists without repetitions, errors before warnings, in reading order. */
export function mergeDiagnostics(first: Diagnostic[], second: Diagnostic[]): Diagnostic[] {
  const known = new Map([...first, ...second].map((diagnostic) => [identity(diagnostic), diagnostic]));
  return [...known.values()].sort(
    (a, b) =>
      Number(a.severity === "warning") - Number(b.severity === "warning") ||
      (a.place?.file ?? "").localeCompare(b.place?.file ?? "") ||
      (a.place?.from ?? 0) - (b.place?.from ?? 0),
  );
}

function identity({ code, message, place }: Diagnostic): string {
  return JSON.stringify([code, message, place?.file, place?.from]);
}
