/**
 * Values of a netlist that a lesson gives a slider. A comment such as
 * `<!-- slide: R2 out 0 [100 to 10k] -->` has the line with a range in place of the value. Other
 * values need a name: `<!-- slide Amplitude in V: V1 in 0 sin(0 [0.1 to 5] 1k) -->`. A `?` stands for
 * any value, such as that of another slider on the same line.
 */

import { cleaned, parseNumber } from "../../schematic/model/numbers";
import { evenRange, type Range } from "../../schematic/model/range";

export interface Slide {
  name: string;
  unit: string;
  /** Whether the lesson gave the name, and it is not that of a part. */
  isNamed: boolean;
  range: Range;
  /** The line before and behind the value. */
  before: string;
  after: string;
}

const UNITS: Record<string, string> = { R: "Ω", C: "F", L: "H" };

export function readSlide(text: string): Slide {
  const [, title, unit, before = "", low = "", high = "", step, after = ""] =
    /^slide(?: (.+?)(?: in (\S+))?)?: ([^[]*)\[(\S+) to (\S+?)(?: step (\S+))?\](.*)$/.exec(text) ?? [];
  const [from, to] = [parseNumber(low), parseNumber(high)];
  if (from === null || to === null) throw new Error(`\`${text}\` is no slider: write \`slide: R1 a b [1k to 10k]\``);
  const word = before.trim().split(/\s/, 1)[0] ?? "";
  const name = title ?? word;
  const known = UNITS[word.charAt(0).toUpperCase()] ?? "";
  if (title === undefined && known === "") throw new Error(`\`${text}\` needs a name for its value`);
  const range = step === undefined ? evenRange(from, to) : { low: from, high: to, log: false, step: parseNumber(step) ?? 0 };
  return { name, isNamed: title !== undefined, unit: unit ?? (title === undefined ? known : ""), range, before: before.trimStart(), after };
}

const VALUE = "[^\\s(){},;]+";

/** A piece of a line as a pattern, in which spaces may be more or fewer, or the line may go on in the next one. */
const pattern = (text: string): string =>
  text
    .split(/\s+/)
    .map((word) => word.replace(/[.*+?^${}()|[\]\\]/g, "\\$&").replaceAll("\\?", VALUE))
    .join("(?:\\s|^\\+)+");

/** Where the value stands in a netlist, or `null` while there is no such line. */
export function placeOf(netlist: string, { before, after }: Slide): { from: number; to: number } | null {
  const found = new RegExp(`^(\\s*${pattern(before)})(${VALUE})${pattern(after)}`, "im").exec(netlist);
  const [, start = "", value = ""] = found ?? [];
  if (!found) return null;
  const from = found.index + start.length;
  return { from, to: from + value.length };
}

/** The value as it stands there. */
export function valueIn(netlist: string, slide: Slide): string | null {
  const place = placeOf(netlist, slide);
  return place && cleaned(netlist.slice(place.from, place.to));
}

export function withValue(netlist: string, slide: Slide, value: string): string {
  const place = placeOf(netlist, slide);
  return place ? netlist.slice(0, place.from) + value + netlist.slice(place.to) : netlist;
}
