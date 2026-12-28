/** Spectra of channels, from the time points of the simulator. */

import { cut } from "../dsp/crossings";
import { wholePeriods } from "../dsp/measure";
import { type QualityResult, qualityOf } from "../dsp/quality";
import { resample, resamplingError } from "../dsp/resample";
import { densities, type Line, peaksOf, type Spectrum, spectrumOf } from "../dsp/spectrum";
import type { WindowName } from "../dsp/windows";
import type { Range } from "./axis";
import type { Channel } from "./channels";
import type { Curve } from "./curves";
import { wholeExtent, type Scene } from "./scene";
import type { SpectrumScale } from "./state";

const LEAST = 2 ** 10;
/** Samples that a channel gets by itself. */
const ENOUGH = 2 ** 17;
/** For all channels and steps together. More would make the page wait. */
const MOST = 2 ** 21;
/** While points still come in. */
const BRIEF = 2 ** 12;

/** The samples of a part of a waveform. */
export interface Sampled {
  samples: Float64Array;
  step: number;
  from: number;
  to: number;
  /** How many whole periods the range was cut to, if it was. */
  periods: number | null;
  window: WindowName;
  /** An estimate of the RMS error of the samples. */
  error: number;
  unit: string;
}

/**
 * Without a window, whole periods fall on bins exactly and need no room beside
 * them, which is best for a few. More periods leave room for a window that also
 * hides what is not quite periodic.
 */
function suitable(periods: number | null): WindowName {
  if (periods === null) return "hann";
  return periods < 16 ? "rectangular" : "blackman-harris";
}

/** Results that are kept for each step: two settings of every channel. */
const KEPT = 12;

/** Keeps the latest few results. */
class Recent<Value> {
  readonly #values = new Map<string, Value>();

  get(key: string, calculate: () => Value): Value {
    const known = this.#values.get(key) ?? calculate();
    this.#values.delete(key);
    this.#values.set(key, known);
    const [oldest] = this.#values.keys();
    if (this.#values.size > KEPT && oldest !== undefined) this.#values.delete(oldest);
    return known;
  }
}

/** The part of the time that the settings ask for. */
export function analysedRange(scene: Scene, screen: Range): Range {
  const { range } = scene.state.spectrum;
  const cursors = scene.state.cursors.time;
  if (range === "screen") return screen;
  if (range === "cursors" && cursors) return [Math.min(...cursors), Math.max(...cursors)];
  return wholeExtent(scene);
}

export function sampled(
  scene: Scene,
  curve: Curve,
  channel: Channel,
  [low, high]: Range,
): Sampled | null {
  const values = curve.values(channel.source);
  if (!values || curve.x.length < 3) return null;
  const { size: wanted, whole, fundamental, window } = scene.state.spectrum;
  const from = Math.max(low, curve.x[0]!);
  const to = Math.min(high, curve.x[curve.x.length - 1]!);
  if (!(to > from)) return null;
  const share = MOST / Math.max(1, (scene.curves.length + (scene.kept?.curves.length ?? 0)) * scene.shown.length);
  const most = 2 ** Math.floor(Math.log2(share));
  const key = [channel.id, JSON.stringify(channel.source), from, to, wanted, window, whole, fundamental, most, scene.running];
  const recent = curve.once("samples", () => new Recent<Sampled>());
  return recent.get(key.join(" "), () => {
    const piece = cut(curve.x, values.real, from, to);
    const periods = whole ? wholePeriods(piece, fundamental && 1 / fundamental) : null;
    const [first, last] = periods?.range ?? [from, to];
    const count = periods?.count ?? null;
    const fitting = 2 ** Math.ceil(Math.log2(2 * piece.x.length));
    const chosen = wanted ?? Math.min(Math.max(fitting, LEAST), scene.running ? BRIEF : ENOUGH);
    const size = Math.max(Math.min(chosen, most), LEAST / 4);
    return {
      samples: resample(piece.x, piece.y, first, last, size),
      step: (last - first) / size,
      from: first,
      to: last,
      periods: count,
      window: window ?? suitable(count),
      error: resamplingError(piece.x, piece.y, first, last),
      unit: values.unit,
    };
  });
}

export interface Analysed extends Sampled {
  spectrum: Spectrum;
  frequencies: Float64Array;
  quality: QualityResult;
  /** The levels of the bins on a scale, calculated once. */
  levels(scale: SpectrumScale): Float64Array;
  peaks(): Line[];
}

export function analysed(
  scene: Scene,
  curve: Curve,
  channel: Channel,
  range: Range,
): Analysed | null {
  const source = sampled(scene, curve, channel, range);
  if (!source) return null;
  const { segments, harmonics, fundamental } = scene.state.spectrum;
  const { window } = source;
  const key = `${source.from} ${source.to} ${source.samples.length} ${JSON.stringify(channel.source)}`;
  const recent = curve.once("spectra", () => new Recent<Analysed>());
  return recent.get(`${key} ${window} ${segments} ${harmonics} ${fundamental}`, () => {
    const spectrum = spectrumOf(source.samples, source.step, window, segments);
    const quality = qualityOf(spectrum, { harmonics, fundamental });
    const known = new Map<SpectrumScale, Float64Array>();
    let peaks: Line[] | null = null;
    return {
      ...source,
      spectrum,
      quality,
      frequencies: spectrum.power.map((_, k) => k * spectrum.binWidth),
      levels(scale) {
        const levels = known.get(scale) ?? levelsOf(spectrum, scale, reference(quality, spectrum));
        known.set(scale, levels);
        return levels;
      },
      peaks: () => (peaks ??= peaksOf(spectrum, 10)),
    };
  });
}

/** The RMS value that 0 dBc stands for. */
const reference = ({ quality }: QualityResult, spectrum: Spectrum) =>
  quality?.fundamental.level ?? peaksOf(spectrum, 1)[0]?.level ?? 1;

function levelsOf(spectrum: Spectrum, scale: SpectrumScale, carrier: number): Float64Array {
  if (scale === "linear") return spectrum.power.map(Math.sqrt);
  const base = scale === "carrier" ? carrier * carrier : 1;
  const powers = scale === "density" ? densities(spectrum) : spectrum.power;
  return powers.map((power) => 10 * Math.log10(power / base));
}

/** The level of a line in a scale, from its RMS value. */
export function levelOf(analysed: Analysed, scale: SpectrumScale, rms: number): number {
  if (scale === "linear") return rms;
  const { spectrum, quality } = analysed;
  const base = scale === "carrier" ? reference(quality, spectrum) : 1;
  return 20 * Math.log10(rms / base);
}

/** The name of a scale for values with a unit. */
export function scaleUnit(scale: SpectrumScale, unit: string): string {
  if (scale === "linear") return unit;
  if (scale === "carrier") return "dBc";
  return scale === "density" ? `dB${unit}/√Hz` : `dB${unit}`;
}
