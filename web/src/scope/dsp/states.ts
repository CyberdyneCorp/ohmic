/**
 * Bits over time, each `0`, `1`, `x` for unknown or `z` for not driven, and the numbers that
 * several of them make. `crates/ohmic-results/src/states.rs` and `bus.rs` do the same.
 */

import { indexAt } from "./crossings";

export const [ZERO, ONE, UNKNOWN, OPEN] = [48, 49, 120, 122] as const;

/** One bit in the rows of a table. */
export interface BitColumn {
  values: Float64Array;
  /** The voltage between 0 and 1, or `null` for a digital node. */
  threshold: number | null;
  /** When it begins and ends to be open, in turn. */
  openings: Float64Array | null;
}

/** When something takes which value. The first one begins with the table. */
export class BusTrace {
  readonly width: number;
  readonly times: Float64Array;
  /** The states of all values one after the other as characters, the highest bit first. */
  readonly states: Uint8Array;

  constructor(width: number, times: Float64Array, states: Uint8Array) {
    this.width = width;
    this.times = times;
    this.states = states;
  }

  get length(): number {
    return this.times.length;
  }

  /** The states of one value. */
  value(index: number): Uint8Array {
    return this.states.subarray(index * this.width, (index + 1) * this.width);
  }

  /** The number of the value at a time, or -1 before the table. */
  at(time: number): number {
    const index = indexAt(this.times, time);
    return this.times[index] === time ? index : index - 1;
  }
}

/** A list of numbers that grows. */
class Growing {
  values: Float64Array;
  length = 0;

  constructor(size: number) {
    this.values = new Float64Array(size);
  }

  push(value: number): void {
    if (this.length === this.values.length) {
      const larger = new Float64Array(2 * this.length + 16);
      larger.set(this.values);
      this.values = larger;
    }
    this.values[this.length++] = value;
  }
}

function levelOf(value: number, threshold: number | null): number {
  if (threshold !== null && !Number.isNaN(value)) return value > threshold ? ONE : ZERO;
  if (threshold === null && value === 1) return ONE;
  return threshold === null && value === 0 ? ZERO : UNKNOWN;
}

function crossing(threshold: number | null, from: number, to: number, before: number, after: number): number {
  const share = threshold === null ? NaN : (threshold - before) / (after - before);
  return Number.isFinite(share) ? from + Math.max(0, Math.min(1, share)) * (to - from) : to;
}

/** The changes of one bit. Of several rows at one time the last one counts. */
export function bitTrace(x: Float64Array, { values, threshold, openings }: BitColumn): BusTrace {
  const [times, states] = [new Growing(16), new Growing(16)];
  const opens = openings ?? new Float64Array(0);
  let [level, passed, shown, before] = [UNKNOWN as number, 0, -1, -1];
  const show = (time: number, state: number) => {
    if (state === shown) return;
    shown = state;
    times.push(time);
    states.push(state);
  };
  const state = () => (passed % 2 === 1 ? OPEN : level);
  for (let row = 0; row < x.length; row++) {
    const time = x[row]!;
    if (x[row + 1] === time) continue;
    const next = levelOf(values[row]!, threshold);
    if (before < 0) {
      while (passed < opens.length && opens[passed]! <= time) passed++;
      level = next;
      show(x[0]!, state());
    } else if (next !== level || (passed < opens.length && opens[passed]! <= time)) {
      const at =
        next === level ? Infinity : crossing(threshold, x[before]!, time, values[before]!, values[row]!);
      for (; passed < opens.length && opens[passed]! <= time; ) {
        const opening = opens[passed]!;
        passed++;
        if (at <= opening) level = next;
        // What closes or opens again at once is no change.
        if (opens[passed] !== opening) show(opening, state());
      }
      if (next !== level) {
        level = next;
        show(at, state());
      }
    }
    before = row;
  }
  return new BusTrace(1, times.values.slice(0, times.length), Uint8Array.from(states.values.subarray(0, states.length)));
}

/** Puts bits together to one number, the highest bit first. */
export function busTrace(bits: readonly BusTrace[]): BusTrace {
  const width = bits.length;
  const most = bits.reduce((sum, bit) => sum + bit.length, 0);
  const [times, states] = [new Float64Array(most), new Uint8Array(most * width)];
  const places = new Uint32Array(width);
  let length = 0;
  if (bits.some((bit) => bit.length === 0)) return new BusTrace(width, times.slice(0, 0), states.slice(0, 0));
  for (;;) {
    let time = Infinity;
    for (let bit = 0; bit < width; bit++) time = Math.min(time, bits[bit]!.times[places[bit]!] ?? Infinity);
    if (time === Infinity) break;
    const start = length * width;
    for (let bit = 0; bit < width; bit++) {
      const trace = bits[bit]!;
      if (trace.times[places[bit]!] === time) states[start + bit] = trace.states[places[bit]!++]!;
      else states[start + bit] = states[start + bit - width]!;
    }
    times[length++] = time;
  }
  return new BusTrace(width, times.slice(0, length), states.slice(0, length * width));
}

export type Radix = "hexadecimal" | "unsigned" | "signed" | "binary";

/** The letter for a digit with a bit that is neither 0 nor 1. */
function unclear(states: Uint8Array): string | null {
  let [unknown, open] = [0, 0];
  for (const state of states) {
    if (state === UNKNOWN) unknown++;
    else if (state === OPEN) open++;
  }
  if (unknown + open === 0) return null;
  if (unknown === states.length) return "x";
  if (open === states.length) return "z";
  return unknown === 0 ? "Z" : "X";
}

/** The number of a value, or `null` with a bit that is neither 0 nor 1. */
export function numberOf(states: Uint8Array, signed: boolean): bigint | null {
  if (unclear(states) !== null) return null;
  const number = BigInt(`0b${String.fromCharCode(...states)}`);
  return signed && states[0] === ONE ? number - (1n << BigInt(states.length)) : number;
}

/**
 * Writes a value. As in Verilog, a digit is `x` or `z` if all of its bits are, `X` if only
 * some are unknown, and otherwise `Z` if some are open. A decimal number is one digit in this
 * respect.
 */
export function writeStates(states: Uint8Array, radix: Radix): string {
  if (radix === "binary") return String.fromCharCode(...states);
  if (radix !== "hexadecimal") return unclear(states) ?? String(numberOf(states, radix === "signed"));
  let text = "";
  for (let end = states.length; end > 0; end -= 4) {
    const digit = states.subarray(Math.max(0, end - 4), end);
    text = (unclear(digit) ?? numberOf(digit, false)!.toString(16)) + text;
  }
  return text;
}
