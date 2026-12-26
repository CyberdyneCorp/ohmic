/** The picture of a spectrogram. */

import { indexAt } from "../dsp/crossings";
import { valueAtShare } from "../model/axis";
import type { ImagePlot } from "../views/plot";
import type { Rect } from "./layout";
import { heat, type Theme } from "./theme";

/** The highest of the bins that fall on each row, so that no line gets lost. */
function rowsOf(plot: ImagePlot, height: number): { first: number; last: number }[] {
  const bin = (row: number) => valueAtShare(plot, 1 - row / height) / plot.binWidth;
  return Array.from({ length: height }, (_, row) => {
    const first = Math.min(plot.bins - 1, Math.max(0, Math.round(bin(row + 1))));
    return { first, last: Math.max(first, Math.min(plot.bins - 1, Math.round(bin(row)) - 1)) };
  });
}

/** The index of the spectrum that is nearest to a time. */
function nearest(times: Float64Array, time: number): number {
  const right = Math.min(indexAt(times, time), times.length - 1);
  const left = Math.max(0, right - 1);
  return time - times[left]! < times[right]! - time ? left : right;
}

let known: { key: unknown[]; picture: HTMLCanvasElement } | null = null;

export function imageOf(plot: ImagePlot, area: Rect, theme: Theme): HTMLCanvasElement | null {
  const [width, height] = [Math.round(area.width), Math.round(area.height)];
  const { levels, axis, top, depth, log, bins, high } = plot;
  const key = [levels, axis.low, axis.high, top, depth, log, high, width, height];
  if (known && key.every((value, index) => value === known?.key[index])) return known.picture;
  const picture = document.createElement("canvas");
  [picture.width, picture.height] = [width, height];
  const context = picture.getContext("2d");
  if (!context) return null;
  const image = context.createImageData(width, height);
  const pixels = new Uint32Array(image.data.buffer);
  const [colours, rows] = [heat(theme), rowsOf(plot, height)];
  const [bottom, scale] = [top - depth, 255 / depth];
  for (let x = 0; x < width; x++) {
    const start = nearest(plot.times, valueAtShare(axis, (x + 0.5) / width)) * bins;
    for (let y = 0; y < height; y++) {
      const { first, last } = rows[y]!;
      let level = bottom;
      for (let i = start + first; i <= start + last; i++) if (levels[i]! > level) level = levels[i]!;
      pixels[y * width + x] = colours[Math.min(255, Math.round((level - bottom) * scale))]!;
    }
  }
  context.putImageData(image, 0, 0);
  known = { key, picture };
  return picture;
}
