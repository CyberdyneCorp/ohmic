/**
 * The oscilloscope. This is a stub: it draws the requested waveforms of the
 * first table that has a scale, without any controls.
 */

import type {
  Mount,
  ScopeEvents,
  ScopeHandle,
  ScopeOptions,
  SimulationResult,
  Waveform,
  WaveformSet,
} from "../contracts";
import { h, svg } from "../dom";
import { Emitter } from "../emitter";
import "./scope.css";

const WIDTH = 1000;
const HEIGHT = 800;
const COLUMNS = 10;
const ROWS = 8;
const CHANNELS = 6;
/** Points of a drawn trace. The real scope must keep peaks when it thins. */
const MOST_POINTS = 2000;

export const mountScope: Mount<ScopeOptions, ScopeHandle> = (element) => {
  const events = new Emitter<ScopeEvents>();
  const traces = svg("g");
  const legend = h("ul", { class: "scope-legend", "aria-label": "Signals" });
  const drawing = svg("svg", { viewBox: `0 0 ${WIDTH} ${HEIGHT}`, role: "img" }, graticule(), traces);
  drawing.setAttribute("aria-label", "Oscilloscope screen");
  const root = h("div", { class: "scope screen" }, drawing, legend);
  element.replaceChildren(root);
  let result: SimulationResult | null = null;
  let extra: string[] = [];

  function show(): void {
    const set = result?.sets.find((set) => set.scale !== null && set.length > 1);
    const waves = set ? choose(set, extra) : [];
    traces.replaceChildren(...waves.map((wave, index) => trace(set?.scale?.real, wave, index)));
    legend.replaceChildren(
      ...waves.map(({ name }, index) => h("li", { "data-channel": channel(index) }, name)),
    );
    events.emit("signals", { shown: waves.map((wave) => wave.name) });
  }

  return {
    on: events.on.bind(events),
    setResult(next) {
      result = next;
      show();
    },
    showSignal(name) {
      extra = [...extra, name];
      show();
    },
    destroy() {
      events.clear();
      root.remove();
    },
  };
};

const channel = (index: number) => (index % CHANNELS) + 1;

function choose(set: WaveformSet, extra: string[]): Waveform[] {
  const wanted = set.waves.filter(({ name, requested }) => requested || extra.includes(name));
  return (wanted.length > 0 ? wanted : set.waves).slice(0, CHANNELS);
}

function graticule(): SVGPathElement {
  const line = (count: number, size: number, draw: (at: number) => string) =>
    Array.from({ length: count + 1 }, (_, index) => draw((index * size) / count)).join("");
  const path =
    line(COLUMNS, WIDTH, (x) => `M${x} 0V${HEIGHT}`) + line(ROWS, HEIGHT, (y) => `M0 ${y}H${WIDTH}`);
  return svg("path", { class: "scope-graticule", d: path });
}

function range(values: Float64Array): [number, number] {
  let [low, high] = [Infinity, -Infinity];
  for (const value of values) {
    low = Math.min(low, value);
    high = Math.max(high, value);
  }
  return high > low ? [low, high] : [low - 1, low + 1];
}

function trace(scale: Float64Array | undefined, wave: Waveform, index: number): SVGElement {
  if (!scale) return svg("g");
  const [left, right] = range(scale);
  const [low, high] = range(wave.real);
  const stride = Math.ceil(scale.length / MOST_POINTS);
  const points = Array.from({ length: Math.ceil(scale.length / stride) }, (_, index) => {
    const row = index * stride;
    const x = (((scale[row] ?? 0) - left) / (right - left)) * WIDTH;
    const y = HEIGHT * (0.9 - (0.8 * ((wave.real[row] ?? 0) - low)) / (high - low));
    return `${x.toFixed(1)},${y.toFixed(1)}`;
  });
  const attributes = { class: "scope-trace", "data-channel": channel(index) };
  return svg("polyline", { ...attributes, points: points.join(" ") });
}
