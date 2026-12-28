/** The controls beside the channels, for each view. */

import { engineering } from "../../units";
import { extremesOf } from "../dsp/decimate";
import { nextStep } from "../dsp/ticks";
import type { WindowName } from "../dsp/windows";
import { type Axis, limited, type Range, shareAt, valueAtShare } from "../model/axis";
import { wholeExtent, nameOf, pick, pickOutput, type Scene, withValues } from "../model/scene";
import { chosenQuantities, quantitiesIn } from "../model/pull";
import type { SpectrumRange, SpectrumScale, State, ViewName } from "../model/state";
import { horizontalChannel } from "../views/plane";
import { isPull } from "../views/smith";
import { timeAxis, triggerOf } from "../views/time";
import type { Desk } from "./desk";
import { choice, type Control, group, numberField, toggle } from "./fields";
import { knob } from "./knob";

const COLUMNS = 10;

export function controlsFor(view: ViewName, desk: Desk): Control[] {
  switch (view) {
    case "time":
      return [horizontal(desk), trigger(desk)];
    case "spectrum":
      return [analyser(desk), partChoice(desk), quality(desk)];
    case "spectrogram":
      return [picture(desk), partChoice(desk)];
    case "xy":
      return [plane(desk)];
    case "bode":
      return [response(desk, true)];
    case "nyquist":
      return [response(desk, false)];
    case "smith":
      return [...(isPull(desk.scene()) ? [contours(desk)] : []), ...marker(desk)];
    default:
      return [];
  }
}

const channelOptions = (scene: Scene) =>
  withValues(scene).shown.map((channel) => [String(channel.id), nameOf(scene, channel)] as const);

/** Changes one of the groups of settings in the state. */
const setter =
  <Key extends "trigger" | "spectrum" | "spectrogram" | "response" | "smith">(desk: Desk, key: Key) =>
  (part: Partial<State[Key]>) =>
    desk.change({ [key]: { ...desk.state()[key], ...part } } as Partial<State>);

function horizontal(desk: Desk): Control {
  const axis = () => timeAxis(desk.scene());
  const show = ({ origin }: Axis, [low, high]: Range) => {
    const [from, to] = limited([low, high], wholeExtent(desk.scene()), false);
    desk.change({ ranges: { ...desk.state().ranges, time: [from - origin, to - origin] } });
  };
  const perDivision = ({ low, high }: Axis) => (high - low) / COLUMNS;
  const middle = ({ low, high, origin }: Axis) => (low + high) / 2 - origin;
  return group("Horizontal", [
    knob({
      label: "Per division",
      turn(direction) {
        const now = axis();
        const size = nextStep(perDivision(now), direction) * COLUMNS;
        const centre = middle(now) + now.origin;
        show(now, [centre - size / 2, centre + size / 2]);
      },
      value: () => perDivision(axis()),
      text: () => engineering(perDivision(axis()), "s", 3),
    }),
    knob({
      label: "Position",
      turn(direction) {
        const now = axis();
        const step = (direction * (now.high - now.low)) / 50;
        show(now, [now.low + step, now.high + step]);
      },
      value: () => middle(axis()),
      text: () => engineering(middle(axis()), "s", 3),
    }),
  ]);
}

function trigger(desk: Desk): Control {
  const set = setter(desk, "trigger");
  const now = () => desk.state().trigger;
  const on = () => now().on;
  const found = () => triggerOf(desk.scene());
  const main = toggle({
    text: "On",
    get: on,
    set(value) {
      set({ on: value, event: 0 });
      desk.change({ ranges: { ...desk.state().ranges, time: value ? firstSweep(desk) : null } });
    },
  });
  // The others do nothing without it, and leave their room to the screen.
  if (!on()) return group("Trigger", [main]);
  return group("Trigger", [
    main,
    choice({
      label: "Channel",
      options: channelOptions(desk.scene()),
      get: () => String(pick(withValues(desk.scene()), now().channel)?.id ?? ""),
      set: (id) => set({ channel: Number(id), level: null, event: 0 }),
    }),
    choice({
      label: "Edge",
      options: [
        ["rising", "Rising"],
        ["falling", "Falling"],
      ],
      get: () => (now().rising ? "rising" : "falling"),
      set: (edge) => set({ rising: edge === "rising", event: 0 }),
    }),
    knob({
      label: "Level",
      turn(direction) {
        const trigger = found();
        if (!trigger) return;
        const step = trigger.channel.gain.perDivision / 10;
        const real = desk.scene().curve.values(trigger.channel.source)!.real;
        const [low, high] = extremesOf(real).of(0, real.length);
        const level = Math.min(high, Math.max(low, trigger.level + direction * step));
        set({ level });
      },
      value: () => found()?.level ?? 0,
      text() {
        const trigger = found();
        const unit = trigger && desk.scene().curve.values(trigger.channel.source)?.unit;
        return trigger ? engineering(trigger.level, unit ?? "", 3) : "off";
      },
    }),
    knob({
      label: "Edge number",
      turn(direction) {
        const trigger = found();
        if (!trigger) return;
        const last = Math.max(0, trigger.edges.length - 1);
        set({ event: Math.min(last, Math.max(0, trigger.event + direction)) });
      },
      value: () => (found()?.event ?? 0) + 1,
      text() {
        const trigger = found();
        if (!trigger) return "off";
        return trigger.edges.length > 0 ? `${trigger.event + 1} of ${trigger.edges.length}` : "none";
      },
    }),
  ]);
}

/** Three periods from the trigger on, which lies one division from the left. */
function firstSweep(desk: Desk): Range {
  const { edges } = triggerOf(desk.scene()) ?? { edges: [] };
  const all = wholeExtent(desk.scene());
  const period = edges.length > 1 ? (edges[edges.length - 1]! - edges[0]!) / (edges.length - 1) : null;
  const size = Math.min(all[1] - all[0], period === null ? Infinity : 3 * period);
  return [-size / COLUMNS, size * (1 - 1 / COLUMNS)];
}

export const WINDOW_TITLES: Record<WindowName, string> = {
  "blackman-harris": "Blackman-Harris",
  hann: "Hann",
  hamming: "Hamming",
  "flat-top": "Flat top",
  rectangular: "Rectangular",
};

const windowChoice = (desk: Desk) =>
  choice({
    label: "Window",
    options: [["", "Automatic"], ...Object.entries(WINDOW_TITLES)] as [WindowName | "", string][],
    get: () => desk.state().spectrum.window ?? "",
    set: (window) => setter(desk, "spectrum")({ window: window || null }),
  });

const analysedChoice = (desk: Desk) =>
  choice({
    label: "Analysed channel",
    options: channelOptions(desk.scene()),
    get: () => String(pickOutput(desk.scene(), desk.state().spectrum.channel)?.id ?? ""),
    set: (id) => setter(desk, "spectrum")({ channel: Number(id) }),
  });

const numbers = (values: number[], text: (value: number) => string) =>
  values.map((value) => [String(value), text(value)] as const);

const kilo = (value: number) => (value >= 1024 ? `${value / 1024} Ki` : String(value));

function analyser(desk: Desk): Control {
  const set = setter(desk, "spectrum");
  const now = () => desk.state().spectrum;
  const scales: [SpectrumScale, string][] = [
    ["decibel", "dBV (RMS)"],
    ["carrier", "dBc"],
    ["density", "dBV/√Hz"],
    ["linear", "Linear (RMS)"],
  ];
  return group("Analyser", [
    windowChoice(desk),
    choice({ label: "Scale", options: scales, get: () => now().scale, set: (scale) => set({ scale }) }),
    choice({
      label: "Range",
      options: numbers([60, 80, 120, 160, 200], (depth) => `${depth} dB`),
      get: () => String(now().depth),
      set: (depth) => set({ depth: Number(depth) }),
      enabled: () => now().scale !== "linear",
    }),
    choice({
      label: "Frequency",
      options: [
        ["log", "Logarithmic"],
        ["linear", "Linear"],
      ],
      get: () => (now().log ? "log" : "linear"),
      set(axis) {
        set({ log: axis === "log" });
        desk.change({ ranges: { ...desk.state().ranges, spectrum: null } });
      },
    }),
    choice({
      label: "Averages",
      options: numbers([1, 2, 4, 8, 16, 32], (count) => (count === 1 ? "None" : String(2 * count - 1))),
      get: () => String(now().segments),
      set: (segments) => set({ segments: Number(segments) }),
    }),
  ]);
}

/** Which part of the time is transformed. */
function partChoice(desk: Desk): Control {
  const set = setter(desk, "spectrum");
  const now = () => desk.state().spectrum;
  const ranges: [SpectrumRange, string][] = [
    ["all", "Everything"],
    ["screen", "On the time screen"],
    ["cursors", "Between the time cursors"],
  ];
  const sizes = Array.from({ length: 11 }, (_, i) => 2 ** (i + 10));
  return group("Samples", [
    choice({
      label: "Time range",
      options: ranges.filter(([name]) => name !== "cursors" || desk.state().cursors.time),
      get: () => (now().range === "cursors" && !desk.state().cursors.time ? "all" : now().range),
      set: (range) => set({ range }),
    }),
    toggle({ text: "Whole periods", get: () => now().whole, set: (whole) => set({ whole }) }),
    choice({
      label: "Points",
      options: [["", "Automatic"], ...numbers(sizes, kilo)] as [string, string][],
      get: () => String(now().size ?? ""),
      set: (size) => set({ size: size === "" ? null : Number(size) }),
    }),
  ]);
}

function quality(desk: Desk): Control {
  const set = setter(desk, "spectrum");
  const now = () => desk.state().spectrum;
  return group("Distortion", [
    analysedChoice(desk),
    numberField({
      label: "Fundamental in Hz",
      automatic: "highest",
      get: () => now().fundamental,
      set: (fundamental) => set({ fundamental }),
    }),
    choice({
      label: "Harmonics up to",
      options: numbers([5, 10, 20, 50], String),
      get: () => String(now().harmonics),
      set: (harmonics) => set({ harmonics: Number(harmonics) }),
    }),
    toggle({ text: "Markers", get: () => now().markers, set: (markers) => set({ markers }) }),
  ]);
}

function picture(desk: Desk): Control {
  const set = setter(desk, "spectrogram");
  const now = () => desk.state().spectrogram;
  const sizes = [64, 128, 256, 512, 1024, 2048, 4096, 8192];
  return group("Spectrogram", [
    analysedChoice(desk),
    windowChoice(desk),
    choice({
      label: "Points in a column",
      options: [["", "Automatic"], ...numbers(sizes, kilo)] as [string, string][],
      get: () => String(now().size ?? ""),
      set: (size) => set({ size: size === "" ? null : Number(size) }),
    }),
    choice({
      label: "Range",
      options: numbers([40, 60, 80, 120], (depth) => `${depth} dB`),
      get: () => String(now().depth),
      set: (depth) => set({ depth: Number(depth) }),
    }),
    choice({
      label: "Frequencies",
      options: numbers([1, 2, 4, 8, 16, 32, 64], (part) => (part === 1 ? "All" : `Lowest 1/${part}`)),
      get: () => String(1 / now().share),
      set: (part) => set({ share: 1 / Number(part) }),
    }),
    toggle({ text: "Logarithmic", get: () => now().log, set: (log) => set({ log }) }),
  ]);
}

const plane = (desk: Desk) =>
  group("Axes", [
    choice({
      label: "Horizontal channel",
      options: channelOptions(desk.scene()),
      get: () => String(horizontalChannel(desk.scene())?.id ?? ""),
      set: (id) => desk.change({ xyChannel: Number(id), boxes: { ...desk.state().boxes, xy: null } }),
    }),
  ]);

function response(desk: Desk, bode: boolean): Control {
  const set = setter(desk, "response");
  const now = () => desk.state().response;
  return group("Response", [
    choice({
      label: "Loop gain",
      options: [["", "None"], ...channelOptions(desk.scene())] as [string, string][],
      get: () => String(desk.scene().shown.find(({ id }) => id === now().loop)?.id ?? ""),
      set: (id) => set({ loop: id === "" ? null : Number(id) }),
    }),
    toggle({
      text: "Opposite sign",
      get: () => now().inverted,
      set: (inverted) => set({ inverted }),
      enabled: () => now().loop !== null,
    }),
    bode
      ? toggle({ text: "Group delay", get: () => now().delay, set: (delay) => set({ delay }) })
      : toggle({
          text: "Negative frequencies",
          get: () => now().mirrored,
          set: (mirrored) => set({ mirrored }),
        }),
  ]);
}

function contours(desk: Desk): Control {
  const set = setter(desk, "smith");
  const now = () => desk.state().smith;
  const quantities = quantitiesIn(desk.scene().table).map(({ column, title }) => [column, title] as const);
  const chosen = (index: 0 | 1) => chosenQuantities(desk.scene())[index]?.column ?? "";
  const steps = (key: "decibel" | "percent", label: string, unit: string, sizes: number[]) =>
    choice({
      label,
      options: [["", "Automatic"], ...numbers(sizes, (size) => `${size} ${unit}`)] as [string, string][],
      get: () => String(now().steps[key] ?? ""),
      set: (size) => set({ steps: { ...now().steps, [key]: size === "" ? null : Number(size) } }),
    });
  return group("Contours", [
    choice({ label: "Solid lines", options: quantities, get: () => chosen(0), set: (first) => set({ first }) }),
    choice({
      label: "Dashed lines",
      options: [["", "None"], ...quantities] as [string, string][],
      get: () => chosen(1),
      set: (second) => set({ second }),
    }),
    steps("decibel", "Decibel steps", "dB", [0.1, 0.2, 0.5, 1, 2, 3, 5, 10]),
    steps("percent", "Percent steps", "%", [0.5, 1, 2, 5, 10, 20]),
    toggle({ text: "Points", get: () => now().points, set: (points) => set({ points }) }),
  ]);
}

/** Moves the marker by hundredths and degrees, for keys and fine places. */
function marker(desk: Desk): Control[] {
  const set = setter(desk, "smith");
  const now = () => desk.state().smith.marker ?? { magnitude: 0, degrees: 0 };
  if (!desk.state().smith.marker) return [];
  const magnitude = knob({
    label: "Magnitude",
    turn(direction) {
      const next = Math.round(100 * now().magnitude + direction) / 100;
      set({ marker: { ...now(), magnitude: Math.max(0, Math.min(1, next)) } });
    },
    value: () => now().magnitude,
    text: () => now().magnitude.toFixed(3),
  });
  const angle = knob({
    label: "Angle",
    turn(direction) {
      const next = Math.round(now().degrees) + direction;
      set({ marker: { ...now(), degrees: next > 180 ? next - 360 : next <= -180 ? next + 360 : next } });
    },
    value: () => now().degrees,
    text: () => `${now().degrees.toFixed(1)}°`,
  });
  return [group("Marker", [magnitude, angle])];
}

/** Moves the cursors in hundredths of the screen, for keys and fine places. */
export function cursorControls(desk: Desk): Control[] {
  const { view } = desk.scene();
  const now = () => desk.state().cursors[view];
  if (!now() || ["xy", "nyquist", "smith"].includes(view)) return [];
  const cursor = (index: 0 | 1) =>
    knob({
      label: `Cursor ${"AB"[index]}`,
      turn(direction) {
        const [axis, places] = [desk.axis(), now()];
        if (!axis || !places) return;
        const next: [number, number] = [...places];
        const share = shareAt(axis, next[index]) + direction / 100;
        next[index] = valueAtShare(axis, Math.max(0, Math.min(1, share)));
        desk.change({ cursors: { ...desk.state().cursors, [view]: next } });
      },
      value: () => now()?.[index] ?? 0,
      text() {
        const [axis, places] = [desk.axis(), now()];
        return axis && places ? engineering(places[index] - axis.origin, axis.unit) : "off";
      },
    });
  return [group("Cursors", [cursor(0), cursor(1)])];
}

/** Steps with their colours, which can be hidden, and the one that is measured. */
export function stepControls(desk: Desk): Control[] {
  const { curves } = desk.scene().table;
  if (curves.length < 2) return [];
  const labels = curves.map(({ label }, index) => label || `step ${index + 1}`);
  const measured = choice({
    label: "Measured step",
    options: labels.map((label, index) => [String(index), label] as const),
    get: () => String(curves.indexOf(desk.scene().curve)),
    set(index) {
      const hidden = new Set(desk.state().hiddenCurves);
      hidden.delete(curves[Number(index)]!.label);
      desk.change({ curve: Number(index), hiddenCurves: hidden });
    },
  });
  const shown = curves.map(({ label }, index) =>
    toggle({
      text: labels[index]!,
      get: () => !desk.state().hiddenCurves.has(label),
      set(show) {
        const hidden = new Set(desk.state().hiddenCurves);
        if (show) hidden.delete(label);
        else hidden.add(label);
        // One step always stays on the screen.
        if (hidden.size < curves.length) desk.change({ hiddenCurves: hidden });
      },
    }),
  );
  shown.forEach(({ element }, index) => {
    const tone = curves.length > 1 ? index / (curves.length - 1) : 1;
    element.classList.add("scope-step");
    element.style.setProperty("--tone", `${40 + 40 * tone}%`);
  });
  return [group("Steps", [measured, ...shown], "scope-steps")];
}
