/** Diagnostics and results, as every part of the page sees them. */

export type Severity = "error" | "warning";

/**
 * A range of a text in UTF-16 units, which is how JavaScript and CodeMirror
 * count. Lines and columns start at 1.
 */
export interface Place {
  /** The included file, or `null` for the netlist itself. */
  file: string | null;
  from: number;
  to: number;
  line: number;
  column: number;
}

export interface Diagnostic {
  severity: Severity;
  /** Stable, such as `E0601`. */
  code: string;
  message: string;
  /** How to fix it, when there is a known way. */
  hint: string | null;
  /** `null` when it concerns the whole netlist. */
  place: Place | null;
}

/** The answer to a check. The netlist did not run. */
export interface CheckReport {
  title: string;
  diagnostics: Diagnostic[];
  /** Good to know, such as which Verilog-A source was read for a compiled model. */
  notes: string[];
  /** Whether it has no errors and asks for an analysis. */
  runnable: boolean;
  /** In the order in which they run. */
  analyses: { name: AnalysisName }[];
  /** Points of `.step` and `sweep`; 1 without them. */
  points: number;
  /** Every voltage and current of the circuit, such as `v(out)`. */
  signals: string[];
  /** What `.save`, `.print` and `.plot` ask for. */
  requested: string[];
}

export type AnalysisName =
  | "op"
  | "dc"
  | "tran"
  | "ac"
  | "noise"
  | "tf"
  | "sens"
  | "pz"
  | "sp"
  | "disto"
  | "stb"
  | "pss"
  | "hb"
  | "pnoise"
  | "pac"
  | "pxf"
  | "loadpull"
  | "env";

export type Quantity =
  | "time"
  | "frequency"
  | "voltage"
  | "current"
  | "logic"
  /** A number on a digital node. */
  | "number"
  | "temperature"
  | "noise-density"
  | "power"
  | "energy"
  /** Percent of a limit. */
  | "percent"
  | "other";

/** One column of numbers. */
export interface Waveform {
  /** Such as `v(out)`, always in lower case. */
  name: string;
  quantity: Quantity;
  /** Such as `V`, or an empty text. */
  unit: string;
  /** The values, or their real parts. Never write to it. */
  real: Float64Array;
  /** The imaginary parts of a complex waveform. */
  imaginary: Float64Array | null;
  /** Whether `.save`, `.print` or `.plot` names it: show these first. */
  requested: boolean;
  /**
   * For a digital node that nothing drives at times, the state `z`: when that begins and
   * ends in turn. Its values are then the level that is left.
   */
  openings?: Float64Array;
}

/** Digital nodes that are the bits of one number, as at a pin of a Verilog module. */
export interface Bus {
  /** Such as `x1.n1.result`. */
  name: string;
  /** The numbers of the first and the last bit, if they have some. */
  range: readonly [first: number, last: number] | null;
  /** The names of the waveforms, the highest bit first. */
  bits: readonly string[];
}

/**
 * The waveforms of one table, all of the same length. An analysis can make
 * several tables: `.noise` adds totals, and `.disto` has one for each product.
 */
export interface WaveformSet {
  /** Unique within a result, and the same in every update of it. */
  id: number;
  /** The index in `SimulationResult.points`. */
  point: number;
  /** The index in `SimulationResult.analyses`. */
  analysis: number;
  /** `tran`, `ac`, `noise`, `integrated noise`, `disto2` and so on. */
  name: string;
  /**
   * What the others depend on: time, frequency or the swept value. `null` for
   * single points such as `op`, `tf`, `pz`. Time steps are not equal.
   */
  scale: Waveform | null;
  /** The values of the outer sweeps of a nested `.dc`, row by row. */
  outer: Waveform[];
  waves: Waveform[];
  /** Left out when there are none. */
  buses?: readonly Bus[];
  length: number;
  complete: boolean;
}

/**
 * The current into every terminal of every element, for the picture of moving
 * charges. It is not one of the results of the user: tables, the oscilloscope
 * and saved files leave it out.
 */
export interface TerminalCurrents {
  /** The `WaveformSet.id` that it belongs to: an `op` or a `tran`. */
  table: number;
  /** Such as `r1` and 0 for its first terminal. Positive currents flow into the element. */
  terminals: readonly { element: string; index: number }[];
  /** In seconds, or a single zero. A long analysis has fewer times here than rows. */
  times: Float64Array;
  /** In amperes: all terminals at the first time, then all at the second and so on. */
  values: Float32Array;
}

/** A `.meas` result. Either `value` or `error` is `null`. */
export interface Measurement {
  name: string;
  value: number | null;
  error: string | null;
}

/** A `.four` result. */
export interface FourierResult {
  signal: string;
  /** The fundamental in hertz. */
  frequency: number;
  dc: number;
  /** From the fundamental up. The phase is in degrees. */
  harmonics: { frequency: number; magnitude: number; phase: number }[];
  /** Total harmonic distortion in percent. */
  distortion: number | null;
  error: string | null;
}

/** How one analysis went at one point of the sweep. */
export interface AnalysisResult {
  measurements: Measurement[];
  fourier: FourierResult[];
  /** What models in Verilog-A wrote, as with `$strobe`. */
  texts: string[];
  /** Why it stopped early. What it had computed until then is kept. */
  error: string | null;
}

/** One point of a sweep, or the only one. */
export interface PointResult {
  index: number;
  /** Such as `r=1e3, c=1e-9`; empty for the netlist as written. */
  label: string;
  values: { name: string; value: number }[];
  /** Why no analysis could run here. */
  error: string | null;
  /**
   * One for each finished entry of `SimulationResult.analyses`. It is empty for
   * an analysis that does not run here, as when `sweep` is for another one.
   */
  analyses: AnalysisResult[];
}

/**
 * - `invalid`: the netlist has errors or asks for nothing, see `diagnostics`
 * - `failed`: some analysis failed, see the errors of points and analyses
 * - `stopped`: by the user
 * - `crashed`: the simulator itself failed, see `message`
 * - `unloaded`: the simulator could not be downloaded, also not after several attempts
 */
export type SimulationStatus = "running" | "done" | "invalid" | "failed" | "stopped" | "crashed" | "unloaded";

export interface SimulationProgress {
  /** The finished share of everything, from 0 to 1. */
  fraction: number;
  point: number;
  analysis: number;
  /** The method that is tried because plain iteration failed. */
  fallback: string | null;
}

/**
 * A simulation as far as it got. Results are never changed: every update is a
 * new object, though its arrays may share memory with older ones.
 */
export interface SimulationResult {
  /** Grows with every simulation. Updates of one simulation share it. */
  run: number;
  status: SimulationStatus;
  /** What a user should know about the status, if there is more to say. */
  message: string | null;
  title: string;
  diagnostics: Diagnostic[];
  /** As in `CheckReport`. */
  notes: string[];
  analyses: { name: AnalysisName }[];
  progress: SimulationProgress;
  points: PointResult[];
  sets: WaveformSet[];
  /** At the first point of the sweep, and only if the request asked for it. */
  currents: TerminalCurrents[];
}

/** One value of the operating point. */
export interface OperatingValue {
  /** Such as `v(out)` or `i(v1)`. */
  name: string;
  value: number;
  unit: string;
}

/** The values of the `.op` analysis at one point; empty without one. */
export function operatingPoint(result: SimulationResult, point = 0): OperatingValue[] {
  const set = result.sets.find((set) => set.name === "op" && set.point === point);
  if (!set || set.length === 0) return [];
  return set.waves.map(({ name, unit, real }) => ({ name, unit, value: real[0] ?? NaN }));
}
