/** Puts the parts of the oscilloscope together: state, screen, controls and tables. */

import type { ScopeEvents, ScopeHandle, SimulationResult } from "../contracts";
import { h } from "../dom";
import { Emitter } from "../emitter";
import type { Layout } from "./draw/layout";
import { type Overlay, Painter, planeScale } from "./draw/painter";
import { themeOf } from "./draw/theme";
import { csvOf, save } from "./export";
import { type Axis, limited, moved, shareAt, valueAtShare, zoomed } from "./model/axis";
import { added, type Channel } from "./model/channels";
import { sourceName, type Table, tablesOf } from "./model/curves";
import { channelsOf, nameOf, type Scene, sceneOf } from "./model/scene";
import { type Box, firstState, type State, VIEW_TITLES, VIEWS } from "./model/state";
import { channelStrip, moreChannels } from "./ui/channels";
import { controlsFor, cursorControls, stepControls } from "./ui/controls";
import type { Desk } from "./ui/desk";
import type { Control } from "./ui/fields";
import { type Gestures, listen } from "./ui/pointer";
import { chosenTraces, resultsOf, traceValue, valueTables } from "./ui/results";
import { reading } from "./ui/tables";
import type { Plot } from "./views/plot";
import { plotOf } from "./views";

/** Milliseconds without a change after which values are measured again. */
const QUIET = 120;
/** How many times as long as a drawing took the scope rests while a simulation runs. */
const REST = 4;
const HELP =
  "Drag to move, double-click to fit. Click the screen first to zoom with the wheel; " +
  "arrow keys, plus, minus and 0 work too.";

export class Scope implements ScopeHandle, Desk {
  readonly #events = new Emitter<ScopeEvents>();
  readonly #root: HTMLElement;
  readonly #canvas = h("canvas", { role: "img" });
  readonly #screen: HTMLElement;
  readonly #now = h("div", { class: "scope-now", "aria-hidden": "true", hidden: true });
  readonly #empty = h("p", { class: "scope-empty" });
  readonly #bar = h("div", { class: "scope-bar" });
  readonly #controls = h("div", { class: "scope-controls" });
  readonly #more = h("div", { class: "scope-controls" });
  readonly #values = h("div", { class: "scope-values" });
  readonly #remarks = h("ul", { class: "scope-remarks" });
  readonly #resize: ResizeObserver;

  #state: State = firstState();
  #result: SimulationResult | null = null;
  #tables: Table[] = [];
  #scene: Scene | null = null;
  #plot: Plot | null = null;
  #layout: Layout | null = null;
  #hover: number | null = null;
  /** The time that the drawing of the circuit shows. */
  #time: number | null = null;
  /** The controls on the page, and what they were made for. */
  #parts: Control[] = [];
  #shape = "";
  #signals = "";
  #frame: number | null = null;
  #timer: ReturnType<typeof setTimeout> | null = null;
  /** Updates of a running simulation before this moment are left out. */
  #restUntil = 0;

  constructor(element: HTMLElement) {
    this.#screen = h(
      "div",
      { class: "scope-screen", tabindex: 0, role: "group", "aria-label": `Screen. ${HELP}` },
      this.#canvas,
      this.#now,
      this.#empty,
    );
    this.#root = h(
      "div",
      { class: "scope" },
      this.#bar,
      h("div", { class: "screen" }, this.#screen),
      this.#controls,
      this.#values,
      this.#remarks,
      this.#more,
    );
    element.replaceChildren(this.#root);
    listen(this.#screen, this.#gestures());
    this.#resize = new ResizeObserver(() => this.#drawSoon());
    this.#resize.observe(this.#screen);
    // Text on the canvas does not change by itself when the fonts arrive.
    void document.fonts?.ready.then(() => this.#drawSoon());
    this.#show();
  }

  // The contract

  on<Name extends keyof ScopeEvents>(name: Name, listener: (event: ScopeEvents[Name]) => void) {
    return this.#events.on(name, listener);
  }

  setResult(result: SimulationResult | null): void {
    const same = result !== null && result.run === this.#result?.run;
    // Large results take a while to draw. The page stays quick when some are skipped;
    // the last one is no longer running, so it always arrives.
    if (same && result.status === "running" && performance.now() < this.#restUntil) return;
    if (!result) this.#state = firstState();
    this.#result = result;
    this.#tables = result ? tablesOf(result).filter(isShown) : [];
    this.#show();
  }

  showSignal(name: string): void {
    const wanted = name.toLowerCase();
    const having = this.#tables.filter(({ signals }) => signals.some(({ name }) => name === wanted));
    const channels = { ...this.#state.channels };
    for (const table of having) channels[table.key] = shownIn(channelsOf(this.#state, table), wanted);
    const current = this.#scene?.table;
    const next = having.find(({ key }) => key === current?.key) ?? having[0];
    if (next) this.change({ channels, table: next.key });
  }

  showTime(time: number | null): void {
    this.#time = time;
    this.#markTime();
  }

  destroy(): void {
    this.#events.clear();
    this.#resize.disconnect();
    if (this.#frame !== null) cancelAnimationFrame(this.#frame);
    if (this.#timer !== null) clearTimeout(this.#timer);
    this.#root.remove();
  }

  // What the controls use

  state(): State {
    return this.#state;
  }

  scene(): Scene {
    const scene = (this.#scene ??= this.#makeScene());
    if (!scene) throw new Error("there is nothing on the screen");
    return scene;
  }

  axis(): Axis | null {
    const plot = this.#plot ?? plotOf(this.scene());
    return plot && plot.kind !== "plane" ? plot.axis : null;
  }

  change(part: Partial<State>): void {
    this.#state = { ...this.#state, ...part };
    this.#show();
  }

  // From the state to the page

  #makeScene(): Scene | null {
    const table =
      this.#tables.find(({ key }) => key === this.#state.table) ??
      this.#tables.find(({ kind }) => kind !== "values") ??
      this.#tables[0];
    if (!table) return null;
    const [first] = VIEWS[table.kind];
    const view = this.#state.views[table.kind] ?? first;
    return sceneOf(this.#state, table, view, this.#result?.status === "running");
  }

  #show(): void {
    this.#scene = this.#makeScene();
    this.#build();
    for (const part of this.#parts) part.refresh();
    this.#tell();
    this.#drawSoon();
    if (this.#timer !== null) clearTimeout(this.#timer);
    this.#timer = setTimeout(() => this.#measure(), QUIET);
  }

  /** Makes the controls again when others are needed, and keeps the focus. */
  #build(): void {
    const scene = this.#scene;
    const channels = scene?.channels.map(({ id, on, source }) => [id, on, source]);
    const steps = scene?.table.curves.map(({ label }) => label);
    const tables = this.#tables.map(({ key }) => key);
    const { cursors: all } = this.#state;
    const cursors = scene && [Boolean(all.time), Boolean(all[scene.view])];
    const signals = scene?.table.signals.length;
    const { on: triggered } = this.#state.trigger;
    const shape = JSON.stringify([
      ...[tables, scene?.table.key, scene?.view, channels, steps, cursors, signals, triggered],
    ]);
    if (shape === this.#shape) return;
    this.#shape = shape;
    const focus = placeOf(this.#root, document.activeElement);
    this.#bar.replaceChildren(...this.#switches());
    const plain = scene && scene.view !== "values";
    const near = plain
      ? [channelStrip(this), ...stepControls(this), ...controlsFor(scene.view, this), ...cursorControls(this)]
      : [];
    const more = plain ? moreChannels(this) : [];
    this.#parts = [...near, ...more];
    this.#controls.replaceChildren(...near.map(({ element }) => element));
    this.#more.replaceChildren(...more.map(({ element }) => element));
    if (focus) elementAt(this.#root, focus)?.focus({ preventScroll: true });
  }

  /** The analyses, the views of the current one, and what can be done with it. */
  #switches(): HTMLElement[] {
    const scene = this.#scene;
    if (!scene) return [];
    const button = (text: string, pressed: boolean | null, press: () => void) => {
      const state = pressed === null ? {} : { "aria-pressed": String(pressed) };
      const element = h("button", { class: "button", type: "button", ...state }, text);
      element.addEventListener("click", press);
      return element;
    };
    const { table, view } = scene;
    const set = (label: string, buttons: HTMLElement[]) =>
      h("div", { class: "scope-switch", role: "group", "aria-label": label }, ...buttons);
    const analyses = this.#tables.map(({ key, title }) =>
      button(title, key === table.key, () => this.change({ table: key })),
    );
    const views = VIEWS[table.kind].map((name) =>
      button(VIEW_TITLES[name], name === view, () =>
        this.change({ views: { ...this.#state.views, [table.kind]: name } }),
      ),
    );
    const cursors = Boolean(this.#state.cursors[view]);
    const tools = [
      ...(view === "xy" || view === "nyquist"
        ? []
        : [button("Cursors", cursors, () => this.#toggleCursors())]),
      button("Fit", null, () => this.#fit()),
      button("PNG", null, () => this.#savePicture()),
      button("CSV", null, () => this.#saveValues()),
    ];
    return [
      ...(analyses.length > 1 ? [set("Analysis", analyses)] : []),
      ...(views.length > 1 ? [set("View", views)] : []),
      ...(view === "values" ? [] : [set("Tools", tools)]),
    ];
  }

  /** Tells the page which signals are on the screen, when others are. */
  #tell(): void {
    const scene = this.#scene;
    const shown = scene ? scene.shown.map((channel) => nameOf(scene, channel)) : [];
    if (shown.join("\n") === this.#signals) return;
    this.#signals = shown.join("\n");
    this.#events.emit("signals", { shown });
  }

  // Drawing

  #drawSoon(): void {
    this.#frame ??= requestAnimationFrame(() => {
      this.#frame = null;
      const start = performance.now();
      this.#draw();
      const end = performance.now();
      this.#restUntil = end + REST * (end - start);
    });
  }

  #draw(): void {
    const scene = this.#scene;
    this.#plot = scene && plotOf(scene);
    const values = scene?.view === "values";
    this.#screen.parentElement!.hidden = values;
    this.#canvas.hidden = !this.#plot;
    this.#empty.hidden = Boolean(this.#plot);
    if (!this.#plot) {
      this.#now.hidden = true;
      this.#empty.textContent = emptyText(this.#result, scene);
      return;
    }
    const { clientWidth: width, clientHeight: height } = this.#screen;
    const context = this.#canvas.getContext("2d");
    if (!context || width === 0) return;
    const ratio = Math.min(devicePixelRatio || 1, 3);
    const [wide, high] = [Math.round(width * ratio), Math.round(height * ratio)];
    if (this.#canvas.width !== wide) this.#canvas.width = wide;
    if (this.#canvas.height !== high) this.#canvas.height = high;
    const painter = new Painter(context, themeOf(this.#root));
    this.#layout = painter.paint(this.#plot, { width, height, ratio }, this.#overlay());
    this.#markTime();
    this.#canvas.setAttribute("aria-label", this.#description());
  }

  /** An element of its own, so that the traces are not drawn again in every frame. */
  #markTime(): void {
    const plot = this.#plot;
    const area = this.#layout?.area;
    const hasTime = this.#scene?.view === "time" && plot !== null && plot.kind !== "plane";
    const share = hasTime && this.#time !== null ? shareAt(plot.axis, this.#time) : NaN;
    const isInside = area !== undefined && share >= 0 && share <= 1;
    this.#now.hidden = !isInside;
    if (!isInside) return;
    const { style } = this.#now;
    style.transform = `translate(${(area.left + share * area.width).toFixed(1)}px, ${area.top}px)`;
    style.height = `${area.height}px`;
  }

  #overlay(): Overlay {
    const plot = this.#plot;
    const cursors = this.#scene ? (this.#state.cursors[this.#scene.view] ?? null) : null;
    if (this.#hover === null || plot?.kind !== "lines") return { cursors, hover: null, legend: null };
    const at = valueAtShare(plot.axis, this.#hover);
    const traces = chosenTraces(plot).map(({ trace }) => trace);
    const legend = plot.legend.map(({ channel, name }) => {
      const mine = traces.filter((trace) => trace.channel === channel);
      return [name, ...mine.map((trace) => reading(traceValue(trace, at), trace.unit))].join("  ");
    });
    return { cursors, hover: at, legend };
  }

  #description(): string {
    const plot = this.#plot;
    const scene = this.#scene;
    if (!plot || !scene) return "";
    const names = plot.legend.map(({ name }) => name).join(", ");
    const steps = scene.curves.length > 1 ? `, ${scene.curves.length} steps` : "";
    return `${scene.table.title}, ${VIEW_TITLES[scene.view]}: ${names}${steps}`;
  }

  /** Measuring can take longer than drawing, so it waits until the picture is still. */
  #measure(): void {
    this.#timer = null;
    const scene = this.#scene;
    if (!scene) {
      this.#values.replaceChildren();
      this.#remarks.replaceChildren();
      return;
    }
    if (scene.view === "values") {
      this.#values.replaceChildren(...valueTables(scene));
      this.#remarks.replaceChildren();
      return;
    }
    const { tables, remarks } = resultsOf(scene, plotOf(scene));
    this.#values.replaceChildren(...tables);
    this.#remarks.replaceChildren(...remarks.map((text) => h("li", {}, text)));
  }

  // Moving around

  #gestures(): Gestures {
    return {
      area: () => (this.#plot ? (this.#layout?.area ?? null) : null),
      move: (x, y) => this.#move(x, y),
      zoom: (factor, x, y) => this.#zoom(factor, x, y),
      fit: () => this.#fit(),
      cursorAt: (x, reach) => this.#cursorAt(x, reach),
      placeCursor: (cursor, x) => this.#placeCursor(cursor, x),
      hover: (x) => {
        if (x === this.#hover) return;
        this.#hover = x;
        this.#drawSoon();
      },
    };
  }

  #move(x: number, y: number): void {
    const plot = this.#plot;
    if (plot?.kind === "plane") return this.#showBox((axis, share) => moved(axis, share), x, y);
    if (plot && x !== 0) this.#showRange(moved(plot.axis, x));
  }

  #zoom(factor: number, x: number, y: number): void {
    const plot = this.#plot;
    if (plot?.kind === "plane") return this.#showBox((axis, share) => zoomed(axis, factor, share), x, y);
    if (plot) this.#showRange(zoomed(plot.axis, factor, x));
  }

  #showRange([from, to]: readonly [number, number]): void {
    const plot = this.#plot;
    if (!plot || plot.kind === "plane" || !this.#scene) return;
    const { log, origin } = plot.axis;
    const [low, high] = limited([from, to], plot.full, log);
    const range = [low - origin, high - origin] as const;
    this.change({ ranges: { ...this.#state.ranges, [this.#scene.view]: range } });
  }

  #showBox(of: (axis: Pick<Axis, "low" | "high" | "log">, share: number) => readonly [number, number], x: number, y: number): void {
    const plot = this.#plot;
    if (plot?.kind !== "plane" || !this.#layout || !this.#scene) return;
    const [across, down] = planeScale(plot, this.#layout.area);
    const axis = ({ range: [low, high] }: { range: readonly [number, number] }) => ({ low, high, log: false });
    const box: Box = {
      x: limited(of(axis(across), x), plot.full.x, false),
      y: limited(of(axis(down), y), plot.full.y, false),
    };
    this.change({ boxes: { ...this.#state.boxes, [this.#scene.view]: box } });
  }

  /** Shows everything, with scales that follow the signals again. */
  #fit(): void {
    const scene = this.#scene;
    if (!scene) return;
    const { table, view, channels } = scene;
    const following = channels.map((channel): Channel => {
      return { ...channel, gain: { ...channel.gain, automatic: true } };
    });
    this.change({
      ranges: { ...this.#state.ranges, [view]: null },
      boxes: { ...this.#state.boxes, [view]: null },
      trigger: { ...this.#state.trigger, on: view === "time" ? false : this.#state.trigger.on },
      channels: view === "time" ? { ...this.#state.channels, [table.key]: following } : this.#state.channels,
    });
  }

  #toggleCursors(): void {
    const plot = this.#plot ?? (this.#scene && plotOf(this.#scene));
    if (!this.#scene || !plot || plot.kind === "plane") return;
    const { view } = this.#scene;
    const { axis } = plot;
    const next = this.#state.cursors[view]
      ? null
      : ([valueAtShare(axis, 0.3), valueAtShare(axis, 0.7)] as [number, number]);
    this.change({ cursors: { ...this.#state.cursors, [view]: next } });
  }

  #cursorAt(x: number, reach: number): 0 | 1 | null {
    const plot = this.#plot;
    const cursors = this.#scene && this.#state.cursors[this.#scene.view];
    if (!cursors || !plot || plot.kind === "plane") return null;
    const [a, b] = cursors.map((value) => Math.abs(shareAt(plot.axis, value) - x));
    if (Math.min(a!, b!) > reach) return null;
    return a! <= b! ? 0 : 1;
  }

  #placeCursor(cursor: 0 | 1, x: number): void {
    const plot = this.#plot;
    const cursors = this.#scene && this.#state.cursors[this.#scene.view];
    if (!this.#scene || !cursors || !plot || plot.kind === "plane") return;
    const next: [number, number] = [...cursors];
    next[cursor] = valueAtShare(plot.axis, x);
    this.change({ cursors: { ...this.#state.cursors, [this.#scene.view]: next } });
  }

  // Files

  #fileName(ending: string): string {
    const title = (this.#result?.title ?? "").replace(/[^\w-]+/g, "-").replace(/^-+|-+$/g, "");
    return `${[title || "ohmic", this.#scene?.view].join("-").toLowerCase()}.${ending}`;
  }

  /** The screen in at least twice its size, for documents. */
  #savePicture(): void {
    const canvas = h("canvas");
    const context = canvas.getContext("2d");
    if (!context || !this.#plot) return;
    const { clientWidth: width, clientHeight: height } = this.#screen;
    const ratio = Math.max(2, devicePixelRatio || 1);
    [canvas.width, canvas.height] = [Math.round(width * ratio), Math.round(height * ratio)];
    const overlay = { ...this.#overlay(), hover: null, legend: null };
    new Painter(context, themeOf(this.#root)).paint(this.#plot, { width, height, ratio }, overlay);
    canvas.toBlob((picture) => picture && save(this.#fileName("png"), picture));
  }

  #saveValues(): void {
    if (!this.#plot || !this.#scene) return;
    const text = csvOf(this.#plot, this.#scene.table);
    save(this.#fileName("csv"), new Blob([text], { type: "text/csv" }));
  }
}

/** An operating point has no axis, and the page shows its values beside the scope. */
const isShown = ({ key, curves }: Table): boolean => curves.length > 0 && !/^op\b/.test(key);

function shownIn(channels: Channel[], name: string): Channel[] {
  const has = channels.some(({ source }) => sourceName(source) === name);
  if (!has) return added(channels, { kind: "signal", name });
  return channels.map((channel) =>
    sourceName(channel.source) === name ? { ...channel, on: true } : channel,
  );
}

function emptyText(result: SimulationResult | null, scene: Scene | null): string {
  if (!result) return "Run a circuit to see its signals here.";
  if (result.status === "running") return "Waiting for the first points.";
  if (!scene && result.sets.some(({ name, length }) => name === "op" && length > 0)) {
    return "An operating point has no waveforms. Its values are under Results.";
  }
  if (!scene) return "This run gave no waveforms.";
  if (scene.shown.length === 0) return "All channels are off.";
  return "There is nothing to draw in this view. It needs more points, or another channel.";
}

/** Which of the controls has the focus, by its place among them. */
function placeOf(root: HTMLElement, element: Element | null): { name: string; index: number } | null {
  if (!element || !root.contains(element)) return null;
  const name = nameFor(element);
  return { name, index: alike(root, name).indexOf(element as HTMLElement) };
}

const elementAt = (root: HTMLElement, { name, index }: { name: string; index: number }) =>
  alike(root, name)[index];

const nameFor = (element: Element) =>
  element.getAttribute("aria-label") ?? element.closest("label, button")?.textContent ?? "";

const alike = (root: HTMLElement, name: string) =>
  [...root.querySelectorAll<HTMLElement>("button, select, input, [tabindex]")].filter(
    (element) => nameFor(element) === name,
  );
