/**
 * Value change dumps, the files of clause 18 of IEEE 1364-2005 that waveform viewers read.
 * `crates/ohmic-results/src/vcd.rs` writes the same files for the other front ends.
 */

import { ONE, ZERO } from "./dsp/states";
import { type BusSource, sourceOf } from "./model/bus";
import type { Curve } from "./model/curves";
import type { Scene } from "./model/scene";

/** What a file holds besides the digital nodes that are in no bus. */
export interface DumpContent {
  buses: BusSource[];
  /** Digital nodes, and those with numbers. */
  nodes: { name: string; isNumber: boolean }[];
  /** Signals with a value for each time step. */
  analog: string[];
}

/** Whether there is something for a file: digital nodes, or a bus that the user made of others. */
export const hasDigital = ({ table, channels }: Scene): boolean =>
  table.signals.some(({ quantity }) => quantity === "logic" || quantity === "number") ||
  channels.some(({ source }) => source.kind === "bus");

/** Everything digital, the buses that the user made, and the analog channels that are on. */
export function contentOf({ table, shown, channels }: Scene): DumpContent {
  const made = channels.flatMap(({ source }) => (source.kind === "bus" ? [source] : []));
  const names = new Set(made.map(({ name }) => name));
  const buses = [...table.buses.filter(({ name }) => !names.has(name)).map(sourceOf), ...made];
  const inBuses = new Set(buses.flatMap(({ bits }) => bits));
  const nodes = table.signals
    .filter(({ name, quantity }) => quantity === "number" || (quantity === "logic" && !inBuses.has(name)))
    .map(({ name, quantity }) => ({ name, isNumber: quantity === "number" }));
  const digital = new Set(nodes.map(({ name }) => name));
  const analog = shown.flatMap(({ source }) =>
    source.kind === "signal" && !digital.has(source.name) && !inBuses.has(source.name) ? [source.name] : [],
  );
  return { buses, nodes, analog };
}

const UNITS = ["s", "ms", "us", "ns", "ps", "fs"];
/** JavaScript counts exactly only up to 2^53, where the program goes up to 2^63. */
const MOST_TICKS = Number.MAX_SAFE_INTEGER;

/** The finest power of ten of a second in which all times can be counted. */
function tickFor(stop: number): number {
  let power = -15;
  while (power < 2 && !(stop * 10 ** -power < MOST_TICKS)) power++;
  return power;
}

function tickText(power: number): string {
  const unit = Math.max(0, Math.ceil(-power / 3));
  return `${10 ** (power + 3 * unit)} ${UNITS[unit]}`;
}

/** The short name of a signal, out of printable characters. */
function codeOf(number: number): string {
  let code = "";
  for (let rest = number; ; ) {
    code += String.fromCharCode(33 + (rest % 94));
    rest = Math.floor(rest / 94);
    if (rest === 0) return code;
    rest--;
  }
}

/** The scopes and the name of a signal. `v(x1.q)` is `q` in `x1`, and `i(x1.v1)` is `i(v1)`. */
function pathOf(name: string): string[] {
  const [, kind, inside] = /^([vi])\(([^(), ]*)\)$/.exec(name) ?? [];
  if (inside === undefined && /[(@*/+]/.test(name)) return ["circuit", name];
  const path = (inside ?? name).split(".");
  if (kind === "i") path.push(`i(${path.pop()})`);
  return path.length === 1 ? ["circuit", ...path] : path;
}

const word = (name: string) => (name === "$end" ? "_$end" : name.replace(/\s/g, "_") || "_");

interface Declaration {
  path: string[];
  /** Kind, bits and code. */
  about: string;
  range: string;
}

function headOf(tick: number, signals: Declaration[]): string {
  let text = `$version ohmic $end\n$timescale ${tickText(tick)} $end\n`;
  const scopes = ({ path }: Declaration) => path.slice(0, -1);
  const compare = (a: string[], b: string[]) => {
    const place = a.findIndex((name, index) => name !== b[index]);
    if (place < 0) return a.length - b.length;
    const other = b[place];
    return other === undefined ? 1 : a[place]! < other ? -1 : 1;
  };
  let around: string[] = [];
  for (const signal of [...signals].sort((a, b) => compare(scopes(a), scopes(b)))) {
    const own = scopes(signal);
    let shared = 0;
    while (shared < around.length && shared < own.length && around[shared] === own[shared]) shared++;
    text += "$upscope $end\n".repeat(around.length - shared);
    for (const scope of own.slice(shared)) text += `$scope module ${word(scope)} $end\n`;
    around = own;
    text += `$var ${signal.about} ${word(signal.path.at(-1)!)}${signal.range} $end\n`;
  }
  return `${text}${"$upscope $end\n".repeat(around.length)}$enddefinitions $end\n`;
}

/** Bits on the left that a reader puts there again are left out. */
function vectorLine(states: Uint8Array, code: string): string {
  if (states.length === 1) return `${String.fromCharCode(states[0]!)}${code}\n`;
  let first = 0;
  while (first + 1 < states.length) {
    const [here, next] = [states[first]!, states[first + 1]!];
    if (!((here === ZERO && next === ONE) || (here === next && here !== ONE))) break;
    first++;
  }
  return `b${String.fromCharCode(...states.subarray(first))} ${code}\n`;
}

/** JavaScript writes infinity as a word that readers do not know. */
const realLine = (value: number, code: string) =>
  `r${Number.isNaN(value) ? "NaN" : String(value).replace("Infinity", "inf")} ${code}\n`;

/** A signal with the times of its values. */
interface Track {
  times: Float64Array;
  /** Whether it changes at events, of which none may be lost. */
  isEvent: boolean;
  line(index: number): string;
  /** The value that comes next, and its tick. */
  next: number;
  tick: number;
}

/**
 * Numbers of digital nodes come out of the solution with the analog ones. What differs by less than
 * this share of the largest one so far is its rounding, and no event.
 */
const ROUNDING = 1e-12;

/** The rows at which a number changes. Of several rows at one time the last one counts. */
function changedRows(x: Float64Array, values: Float64Array, isEvent: boolean): { times: Float64Array; rows: Uint32Array } {
  const [times, rows] = [new Float64Array(x.length), new Uint32Array(x.length)];
  let [length, largest] = [0, 0];
  for (let row = 0; row < x.length; row++) {
    if (x[row + 1] === x[row]) continue;
    const [value, last] = [values[row]!, values[rows[Math.max(0, length - 1)]!]!];
    const isSame = Object.is(value, last) || (isEvent && Math.abs(value - last) <= ROUNDING * largest);
    if (length > 0 && isSame) continue;
    largest = Math.max(largest, Math.abs(value));
    times[length] = x[row]!;
    rows[length++] = row;
  }
  return { times: times.subarray(0, length), rows: rows.subarray(0, length) };
}

/** Characters after which a piece is complete. */
const PIECE = 1 << 16;

/** All changes in the order of time, after the values at the start. */
function changesOf(tracks: Track[], x: Float64Array, tickOf: (time: number) => number): string[] {
  const start = tickOf(x[0] ?? 0);
  const pieces: string[] = [];
  let text = `#${start}\n$dumpvars\n${tracks.map((track) => track.line(0)).join("")}$end\n`;
  const queue = new Queue();
  /** Goes to the next value of a signal. A second one in a tick moves to the tick after. */
  const advance = (track: Track) => {
    const { times, isEvent } = track;
    let tick = track.tick;
    track.next++;
    if (!isEvent) while (track.next + 1 < times.length && tickOf(times[track.next + 1]!) === tickOf(times[track.next]!)) track.next++;
    if (track.next >= times.length) return;
    tick = Math.max(tickOf(times[track.next]!), isEvent ? tick + 1 : tick);
    track.tick = tick;
    queue.push(track);
  };
  for (const track of tracks) {
    track.tick = start;
    advance(track);
  }
  let now = start;
  for (let track = queue.pop(); track; track = queue.pop()) {
    if (track.tick > now) {
      now = track.tick;
      text += `#${now}\n`;
    }
    text += track.line(track.next);
    if (text.length > PIECE) {
      pieces.push(text);
      text = "";
    }
    advance(track);
  }
  const end = tickOf(x[x.length - 1] ?? 0);
  return [...pieces, end > now ? `${text}#${end}\n` : text];
}

/** Signals by the tick of their next value: a binary heap. */
class Queue {
  readonly #all: Track[] = [];

  push(track: Track): void {
    const all = this.#all;
    let place = all.length;
    while (place > 0) {
      const above = (place - 1) >> 1;
      if (all[above]!.tick <= track.tick) break;
      all[place] = all[above]!;
      place = above;
    }
    all[place] = track;
  }

  pop(): Track | undefined {
    const all = this.#all;
    const first = all[0];
    const last = all.pop();
    if (all.length === 0 || !last) return first;
    let place = 0;
    for (;;) {
      let below = 2 * place + 1;
      if (below >= all.length) break;
      if (below + 1 < all.length && all[below + 1]!.tick < all[below]!.tick) below++;
      if (all[below]!.tick >= last.tick) break;
      all[place] = all[below]!;
      place = below;
    }
    all[place] = last;
    return first;
  }
}

/** The file in pieces. */
export function vcdOf(curve: Curve, { buses, nodes, analog }: DumpContent): string[] {
  const tick = tickFor(curve.x[curve.x.length - 1] ?? 0);
  const scale = 10 ** -tick;
  const signals: Declaration[] = [];
  const tracks: Track[] = [];
  const add = (
    name: string,
    kind: string,
    range: string,
    { times, isEvent }: { times: Float64Array; isEvent: boolean },
    line: (index: number, code: string) => string,
  ) => {
    const code = codeOf(signals.length);
    signals.push({ path: pathOf(name), about: `${kind} ${code}`, range });
    tracks.push({ times, isEvent, line: (index) => line(index, code), next: 0, tick: 0 });
  };
  for (const bus of buses) {
    const states = curve.states(bus);
    if (!states) continue;
    const [left, right] = bus.range ?? [bus.bits.length - 1, 0];
    const line = (index: number, code: string) => vectorLine(states.value(index), code);
    add(bus.name, `wire ${states.width}`, ` [${left}:${right}]`, { times: states.times, isEvent: true }, line);
  }
  const real = (name: string, isEvent: boolean) => {
    const values = curve.values({ kind: "signal", name })?.real;
    if (!values) return;
    const { times, rows } = changedRows(curve.x, values, isEvent);
    add(name, "real 64", "", { times, isEvent }, (index, code) => realLine(values[rows[index]!]!, code));
  };
  for (const { name, isNumber } of nodes) {
    const states = isNumber ? null : curve.bit(name, 0);
    if (isNumber) real(name, true);
    else if (states) {
      const line = (index: number, code: string) => vectorLine(states.value(index), code);
      add(name, "wire 1", "", { times: states.times, isEvent: true }, line);
    }
  }
  for (const name of analog) real(name, false);
  return [headOf(tick, signals), ...changesOf(tracks, curve.x, (time) => Math.round(time * scale))];
}
