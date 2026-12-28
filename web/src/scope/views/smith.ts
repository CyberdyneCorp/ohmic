/** Smith charts: contours of a load-pull, and reflections over frequency. */

import { fromPolar, impedanceOf, type Point, toPolar } from "../dsp/smith";
import type { Curve, Source } from "../model/curves";
import {
  chosenQuantities,
  contoursOf,
  holesOf,
  onChartOf,
  optimumOf,
  placesOf,
  type Quantity,
  referenceOf,
  shownValues,
  valueAtPlace,
} from "../model/pull";
import { nameOf, type Scene } from "../model/scene";
import { engineering } from "../../units";
import { boxAround, planeBox } from "./plane";
import { type Block, type ContourSet, type Peak, type SmithPlot, type Trace, tracesOf } from "./plot";

/** The colours of the two quantities, and what tells them apart without colours. */
const FIRST_CHANNEL = 1;

/** The whole chart with some room for labels. */
const CHART = { x: [-1.08, 1.08], y: [-1.08, 1.08] } as const;

export const smithPlot = (scene: Scene): SmithPlot | null =>
  scene.table.kind === "pull" ? pullPlot(scene) : reflectionPlot(scene);

/** Whether the scene has contours, which need no channels. */
export const isPull = (scene: Scene): boolean => scene.view === "smith" && scene.table.kind === "pull";

export function markerOf({ state }: Scene): Point | null {
  const { marker } = state.smith;
  return marker && fromPolar(marker.magnitude, marker.degrees);
}

function pullPlot(scene: Scene): SmithPlot | null {
  const { curve, state } = scene;
  const places = placesOf(curve);
  if (places.length === 0) return null;
  const quantities = chosenQuantities(scene);
  const sets = quantities.map((quantity, index): ContourSet => {
    const { step, contours } = contoursOf(scene, quantity);
    return { channel: FIRST_CHANNEL + index, dashed: index > 0, unit: quantity.unit, step, contours };
  });
  return {
    kind: "smith",
    box: planeBox(scene, CHART),
    full: CHART,
    square: true,
    reference: referenceOf(curve),
    traces: [],
    sets,
    points: state.smith.points ? places : [],
    holes: state.smith.points ? holesOf(curve) : [],
    peaks: quantities.flatMap((quantity, index) => peaksOf(scene, quantity, index)),
    legend: quantities.map(({ title, unit }, index) => {
      const { contours, step } = sets[index]!;
      // A difference of powers in dBm is a ratio.
      const every = contours.length > 0 ? `every ${step} ${unit === "%" ? "%" : "dB"}` : "";
      return { channel: FIRST_CHANNEL + index, name: title, text: `${title}  ${every}`.trim() };
    }),
    blocks: () => scene.curves.map((curve) => pullBlock(curve, quantities)),
  };
}

/** The best place of every step on the screen, the measured one last and with its value. */
function peaksOf(scene: Scene, quantity: Quantity, index: number): Peak[] {
  const [channel, shape] = [FIRST_CHANNEL + index, index > 0 ? "square" : "diamond"] as const;
  const { curves, curve: chosen } = scene;
  const ordered = [...curves.filter((curve) => curve !== chosen), chosen];
  return ordered.flatMap((curve) => {
    const best = optimumOf(curve, quantity);
    if (!best) return [];
    const strong = curve === chosen;
    const text = strong ? valueText(best.value, quantity.unit) : curve.label;
    return [{ shape, channel, place: onChartOf(chosen, curve, best.place), text, strong }];
  });
}

/** Points, not contours: another program can draw its own from them. */
function pullBlock(curve: Curve, quantities: Quantity[]): Block {
  const reference = referenceOf(curve);
  const places = placesOf(curve);
  const impedances = reference === null ? [] : places.map((place) => impedanceOf(place, reference));
  const place = [
    { name: "Reflection, real part", values: places.map(({ re }) => re) },
    { name: "Reflection, imaginary part", values: places.map(({ im }) => im) },
  ];
  const impedance = [
    { name: "Resistance (Ω)", values: impedances.map(({ r }) => r) },
    { name: "Reactance (Ω)", values: impedances.map(({ x }) => x) },
  ];
  const values = quantities.map((quantity) => {
    return { name: `${quantity.title} (${quantity.unit})`, values: shownValues(curve, quantity) };
  });
  return { step: curve.label, columns: [...place, ...(reference === null ? [] : impedance), ...values] };
}

// S-parameters

/** `s_1_1`, but not `s_2_1`, which is no reflection and has no impedance. */
export const isReflection = (source: Source): boolean =>
  source.kind === "signal" && /^s_(\d+)_\1$/.test(source.name);

function reflectionPlot(scene: Scene): SmithPlot | null {
  const reflections = { ...scene, shown: scene.shown.filter(({ source }) => isReflection(source)) };
  const traces = tracesOf(reflections, (curve, { source }) => {
    const values = curve.values(source);
    return values?.imaginary ? { x: values.real, y: values.imaginary, unit: "" } : null;
  });
  if (traces.length === 0) return null;
  const beyond = traces.some(({ x, y }) => x.some((re, i) => Math.hypot(re, y[i]!) > 1.05));
  const full = beyond ? boxAround(traces, [[-1, -1], [1, 1]]) : CHART;
  return {
    kind: "smith",
    box: planeBox(scene, full),
    full,
    square: true,
    reference: null,
    traces,
    sets: [],
    points: [],
    holes: [],
    peaks: traces.filter(({ strong }) => strong).flatMap((trace) => endsOf(trace, scene.curve.x)),
    legend: reflections.shown.map((channel) => {
      const name = nameOf(scene, channel);
      return { channel: channel.id, name, text: name };
    }),
    blocks: () =>
      scene.curves.map((curve) => ({
        step: curve.label,
        columns: [
          { name: "Frequency (Hz)", values: curve.x },
          ...traces
            .filter(({ step, kept }) => step === curve.label && kept === undefined)
            .flatMap(({ name, x, y }) => [
              { name: `${name} real part`, values: x },
              { name: `${name} imaginary part`, values: y },
            ]),
        ],
      })),
  };
}

/** The first and the last frequency, which tell the way that a trace goes. */
const endsOf = ({ channel, x, y }: Trace, frequencies: Float64Array): Peak[] =>
  [0, x.length - 1].map((i) => ({
    shape: "dot",
    channel,
    place: { re: x[i]!, im: y[i]! },
    text: engineering(frequencies[i]!, "Hz", 3),
    strong: false,
  }));

// Reading the chart

const plain = (value: number) => String(Number(value.toPrecision(4))).replace("-", "−");

export function reflectionText(place: Point): string {
  const { magnitude, degrees } = toPolar(place);
  const angle = degrees.toFixed(1).replace(/^-(?=0\.0$)/, "").replace("-", "−");
  return `${magnitude.toFixed(3)} ∠ ${angle}°`;
}

/** Such as `24.6 + j3.92 Ω`, or in multiples of the reference where that is not known. */
export function impedanceText(place: Point, reference: number | null): string {
  const { r, x } = impedanceOf(place, reference ?? 1);
  if (!Number.isFinite(r)) return "open (∞)";
  const unit = reference === null ? "× z0" : "Ω";
  const sum = `${plain(r)} ${x < 0 ? "−" : "+"} j${plain(Math.abs(x))}`;
  return reference === null ? `(${sum}) ${unit}` : `${sum} ${unit}`;
}

export function valueText(value: number, unit: string): string {
  if (Number.isNaN(value)) return "–";
  if (value === -Infinity) return `−∞ ${unit}`;
  return `${value.toFixed(2).replace(/^-(?=0\.00$)/, "").replace("-", "−")} ${unit}`;
}

export interface ChartReading {
  /** The reflection coefficient and the impedance. */
  place: [reflection: string, impedance: string];
  /** One text for each entry of the legend. */
  values: string[];
}

/** What a place on the chart means, with the values between the points around it. */
export function readChart(scene: Scene, plot: SmithPlot, place: Point): ChartReading {
  const values =
    scene.table.kind === "pull"
      ? chosenQuantities(scene).map((quantity) => valueText(valueAtPlace(scene.curve, quantity, place), quantity.unit))
      : plot.legend.map(({ channel }) => frequencyNear(scene, plot, channel, place));
  return { place: [reflectionText(place), impedanceText(place, plot.reference)], values };
}

/** The frequency at which a reflection comes closest to a place. */
function frequencyNear({ curve }: Scene, { traces }: SmithPlot, channel: number, { re, im }: Point): string {
  const trace = traces.find((trace) => trace.channel === channel && trace.strong);
  if (!trace) return "–";
  let [best, least] = [0, Infinity];
  trace.x.forEach((x, i) => {
    const distance = Math.hypot(x - re, trace.y[i]! - im);
    if (distance < least) [best, least] = [i, distance];
  });
  return `nearest at ${engineering(curve.x[best] ?? NaN, "Hz")}`;
}
