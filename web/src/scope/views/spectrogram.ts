/** The spectrum of one channel against time. */

import { type Spectrogram, spectrogramOf } from "../dsp/spectrogram";
import { sampled, scaleUnit } from "../model/analysis";
import { axisFor, pickOutput, type Scene } from "../model/scene";
import { type ImagePlot, legendOf } from "./plot";
import { analysedPart } from "./spectrum";

/** More than this can hardly be seen. */
const COLUMNS = 400;

/** Pieces that are short enough to follow changes and long enough to tell lines apart. */
export function pieceSize(scene: Scene, samples: number): number {
  const middle = 2 ** Math.round(Math.log2(Math.sqrt(samples)) + 0.5);
  return Math.min(scene.state.spectrogram.size ?? middle, samples / 2);
}

export function spectrogramPlot(scene: Scene): ImagePlot | null {
  const channel = pickOutput(scene, scene.state.spectrum.channel);
  const { log, depth, share } = scene.state.spectrogram;
  const source = channel && sampled(scene, scene.curve, channel, analysedPart(scene));
  if (!channel || !source) return null;
  // The pieces are not whole periods, so a rectangular window would blur them.
  const window = scene.state.spectrum.window ?? "hann";
  const size = pieceSize(scene, source.samples.length);
  const found = latest(source.samples, `${size} ${window}`, () =>
    spectrogramOf(source.samples, source.step, { window, size, columns: COLUMNS }),
  );
  const { binWidth, bins, levels, highest } = found;
  return {
    kind: "image",
    axis: axisFor(scene, [source.from, source.to], { title: "Time", unit: "s" }),
    full: [source.from, source.to],
    low: log ? binWidth : 0,
    high: Math.max((bins - 1) * share, 2) * binWidth,
    log,
    times: found.times,
    binWidth,
    bins,
    levels,
    top: Math.ceil(highest / 10) * 10 || 0,
    depth,
    unit: scaleUnit("decibel", source.unit),
    legend: legendOf({ ...scene, shown: [channel] }),
  };
}

let known: { samples: Float64Array; key: string; found: Spectrogram } | null = null;

function latest(samples: Float64Array, key: string, calculate: () => Spectrogram): Spectrogram {
  if (known?.samples !== samples || known.key !== key) known = { samples, key, found: calculate() };
  return known.found;
}
