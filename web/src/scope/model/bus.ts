/** Buses: what a user writes, and the numbers of their bits. */

import type { Bus, Waveform } from "../../contracts";
import { parseNumber } from "./number";

/** A bus that a channel can show. */
export interface BusSource extends Bus {
  kind: "bus";
  /** The voltage between 0 and 1 for bits on analog nodes, or `null` for the middle of their range. */
  threshold: number | null;
}

const WIDEST = 4096;

export const sourceOf = ({ name, range, bits }: Bus): BusSource => ({ kind: "bus", name, range, bits, threshold: null });

/** The name of the bit at a place, counted from the highest one. */
export function bitName({ name, range, bits }: Bus, place: number): string {
  const number = !range ? bits.length - 1 - place : range[0] >= range[1] ? range[0] - place : range[0] + place;
  return `${name}[${number}]`;
}

/**
 * Reads what a user writes: `d[7:0]` for the nodes `d[7]` to `d[0]`, which can also be called
 * `d<7>`, `d_7` or `d7`, or a list `a,b,c` that begins with the highest bit. `name=` in front gives
 * another name, and `@1.2` at the end the voltage between 0 and 1. Gives a sentence for a mistake.
 * The command line reads the same, in `crates/ohmic-results/src/bus.rs`.
 */
export function parseBus(text: string, signals: readonly Waveform[]): BusSource | string {
  const whole = text.trim();
  const at = whole.lastIndexOf("@");
  const threshold = at < 0 ? null : parseNumber(whole.slice(at + 1));
  if (at >= 0 && threshold === null) return `“${whole}” has no voltage after @.`;
  const rest = at < 0 ? whole : whole.slice(0, at);
  const equals = rest.indexOf("=");
  const given = equals < 0 ? null : rest.slice(0, equals).trim();
  if (given === "") return `“${whole}” has no name before =.`;
  const nodes = rest.slice(equals + 1).trim();
  const known = nodesOf(signals);
  const parts = nodes.split(",").map((part) => part.trim());
  const bits: string[] = [];
  let single: Pick<Bus, "name" | "range"> | null = null;
  for (const part of parts) {
    const range = /^(.*)(?:\[\s*(-?\d+)\s*:\s*(-?\d+)\s*\]|<\s*(-?\d+)\s*:\s*(-?\d+)\s*>)$/.exec(part);
    if (range) {
      const [base, left, right] = [range[1]!, Number(range[2] ?? range[4]), Number(range[3] ?? range[5])];
      const found = numbered(known, base, left, right);
      if (typeof found === "string") return found;
      bits.push(...found);
      if (parts.length === 1) single = { name: base, range: [left, right] };
    } else {
      const found = known.get(part.toLowerCase());
      if (!found) return `There is no node “${part}”.`;
      bits.push(found);
    }
  }
  if (bits.length < 2) return "A bus has several bits, as in d[7:0] or sum=c,s1,s0.";
  if (bits.length > WIDEST) return `A bus has at most ${WIDEST} bits.`;
  return { kind: "bus", name: given ?? single?.name ?? parts.join(","), range: single?.range ?? null, bits, threshold };
}

/** The signals by the names of their nodes, and by their own. */
function nodesOf(signals: readonly Waveform[]): Map<string, string> {
  const known = new Map<string, string>();
  for (const { name } of signals) {
    const own = name.toLowerCase();
    const node = /^v\((.*)\)$/.exec(own)?.[1];
    for (const key of [node, own]) if (key !== undefined && !known.has(key)) known.set(key, name);
  }
  return known;
}

function numbered(known: Map<string, string>, base: string, left: number, right: number): string[] | string {
  const size = Math.abs(left - right) + 1;
  if (size > WIDEST) return `A bus has at most ${WIDEST} bits.`;
  const numbers = Array.from({ length: size }, (_, place) => (left >= right ? left - place : left + place));
  const styles = [["[", "]"], ["<", ">"], ["_", ""], ["", ""]] as const;
  for (const [open, close] of styles) {
    const found = numbers.map((number) => known.get(`${base}${open}${number}${close}`.toLowerCase()));
    if (found.every((name) => name !== undefined)) return found;
  }
  return `There are no nodes “${base}${left}” to “${base}${right}”, “${base}[${left}]” and so on.`;
}
