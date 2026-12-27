import type { Scene } from "../model/scene";
import { xyPlot } from "./plane";
import type { Plot } from "./plot";
import { bodePlot, nyquistPlot } from "./response";
import { isPull, smithPlot } from "./smith";
import { spectrogramPlot } from "./spectrogram";
import { spectrumPlot } from "./spectrum";
import { noisePlot, sweepPlot } from "./sweep";
import { timePlot } from "./time";

const PLOTS = {
  time: timePlot,
  spectrum: spectrumPlot,
  spectrogram: spectrogramPlot,
  xy: xyPlot,
  bode: bodePlot,
  nyquist: nyquistPlot,
  sweep: sweepPlot,
  smith: smithPlot,
  noise: noisePlot,
  values: () => null,
};

/** What the current view draws, or `null` when there is nothing to draw. */
export function plotOf(scene: Scene): Plot | null {
  const plot: Plot | null = PLOTS[scene.view](scene);
  if (!plot || (scene.shown.length === 0 && !isPull(scene))) return null;
  // A single load is worth a chart, a single time no curve.
  if (plot.kind === "image" || isPull(scene)) return plot;
  const traces = plot.kind === "lines" ? plot.panes.flatMap((pane) => pane.traces) : plot.traces;
  return traces.some(({ x }) => x.length > 1) ? plot : null;
}
