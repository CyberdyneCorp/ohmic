import type { Scene } from "../model/scene";
import { xyPlot } from "./plane";
import type { Plot } from "./plot";
import { bodePlot, nyquistPlot } from "./response";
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
  noise: noisePlot,
  values: () => null,
};

/** What the current view draws, or `null` when there is nothing to draw. */
export function plotOf(scene: Scene): Plot | null {
  const plot: Plot | null = PLOTS[scene.view](scene);
  if (!plot || scene.shown.length === 0) return null;
  const traces =
    plot.kind === "lines" ? plot.panes.flatMap((pane) => pane.traces) : plot.kind === "plane" ? plot.traces : null;
  if (!traces) return plot;
  return traces.some(({ x }) => x.length > 1) ? plot : null;
}
