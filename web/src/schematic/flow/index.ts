/**
 * The moving picture: charges on the wires of a drawing, driven by the currents
 * of its last simulation. It says on its own when it runs: only while it is on,
 * playing and visible.
 */

import { SCALES } from "../../charges";
import type { OperatingValue, SimulationResult } from "../../contracts";
import type { Circuit } from "../model/netlist";
import type { Viewport } from "../view/viewport";
import { Bar } from "./bar";
import { Layer, Scene } from "./layer";
import { levelsOf } from "./levels";
import { findCurrents, Recording } from "./recording";
import { usualRate } from "./rates";
import { loadSettings, saveSettings, type Settings } from "./settings";
import { hasName, livePins, pinsOfNet, tracksOf } from "./tracks";
import "./flow.css";

/** Real seconds that a frame may count for. After a pause of the page, nothing jumps. */
const LONGEST_FRAME = 0.1;
/** Milliseconds for which a value stays, so that one can read it. */
const READABLE = 200;
const NOT_RUN = "Run the circuit to see its currents.";

export interface FlowEvents {
  /** Somebody turned it on or off. */
  turned(isOn: boolean): void;
  /** The values at the present time are other ones, or there are none any more. */
  values(): void;
  /** The time that the picture shows, or `null` when it shows none. */
  time(time: number | null): void;
}

export class Flow {
  readonly #layer = new Layer();
  readonly #bar: Bar;
  readonly #viewport: Pick<Viewport, "transform">;
  readonly #size: () => { width: number; height: number };
  readonly #events: FlowEvents;
  readonly #dark = matchMedia("(prefers-color-scheme: dark)");
  readonly #watcher: IntersectionObserver | null;
  #settings: Settings = loadSettings();
  #circuit: Circuit | null = null;
  #result: SimulationResult | null = null;
  #reason = NOT_RUN;
  /** Whether this drawing has run. Until then the sheet has the room of the bar. */
  #hasRun = false;
  #scene: Scene | null = null;
  /** The nodes whose wires show no charges, because nobody can tell where their current goes. */
  #unknown: string[] = [];
  /** Drawn while a part is dragged, when the wires are elsewhere. */
  #isMoved = false;
  #isInView = true;
  #isPlaying: boolean;
  #time = 0;
  #frame: number | null = null;
  #last: number | null = null;
  #written = 0;

  constructor(viewport: Pick<Viewport, "transform">, size: () => { width: number; height: number }, events: FlowEvents) {
    this.#viewport = viewport;
    this.#size = size;
    this.#events = events;
    // Whoever wants less motion gets a still picture first, and can start it.
    this.#isPlaying = !matchMedia("(prefers-reduced-motion: reduce)").matches;
    this.#bar = new Bar({
      play: (isPlaying) => this.#play(isPlaying),
      seek: (share) => this.#seek(share),
      setRate: (rate) => this.#set({ rate: { rate, usual: this.#usualRate } }),
      setRepeating: (isRepeating) => this.#set({ isRepeating }),
      setScale: (scale) => this.#set({ scale }),
    });
    this.#bar.element.hidden = true;
    this.#watcher =
      typeof IntersectionObserver === "undefined"
        ? null
        : new IntersectionObserver((entries) => {
            this.#isInView = entries.at(-1)?.isIntersecting ?? true;
            this.#wake();
          });
    document.addEventListener("visibilitychange", this.#wake);
    this.#dark.addEventListener("change", this.#recolour);
  }

  get canvas(): HTMLElement {
    return this.#layer.element;
  }

  get bar(): HTMLElement {
    return this.#bar.element;
  }

  get isOn(): boolean {
    return this.#settings.isOn;
  }

  get legend(): HTMLElement {
    return this.#bar.legend;
  }

  /** Whether it shows other times than the operating point. */
  get isMoving(): boolean {
    return this.#scene !== null && !this.#scene.recording.isSteady;
  }

  /** A voltage or current at the time that is shown. */
  readonly valueOf = (signal: string): OperatingValue | null =>
    this.#scene?.recording.valueOf(signal) ?? null;

  /** Why nothing moves although it is on, or an empty text. */
  get reason(): string {
    return this.#scene || !this.isOn ? "" : this.#reason;
  }

  toggle(): void {
    this.#set({ isOn: !this.isOn });
    this.#build();
    this.#events.turned(this.isOn);
  }

  /** `reason` says why there is no result. */
  setResult(result: SimulationResult | null, reason = NOT_RUN): void {
    if (result === this.#result && reason === this.#reason) return;
    this.#result = result;
    this.#reason = reason;
    this.#hasRun ||= result !== null || reason !== NOT_RUN;
    this.#build();
  }

  /** Another drawing is opened. */
  forget(): void {
    this.#result = null;
    this.#reason = NOT_RUN;
    this.#hasRun = false;
    this.#build();
  }

  setCircuit(circuit: Circuit): void {
    this.#circuit = circuit;
    if (this.#scene) this.#build();
  }

  /** While parts are dragged, the picture would not fit to the drawing. */
  setMoved(isMoved: boolean): void {
    if (isMoved === this.#isMoved) return;
    this.#isMoved = isMoved;
    this.#wake();
    // Not in the next frame: there may be none, and the wires are elsewhere already.
    this.#draw();
  }

  /** The sheet was moved, zoomed or changed its size. */
  refreshView(): void {
    // A running picture is drawn anyway before the page is.
    if (this.#frame === null) this.#draw();
  }

  watch(element: HTMLElement): void {
    this.#watcher?.observe(element);
  }

  destroy(): void {
    this.#stop();
    this.#watcher?.disconnect();
    document.removeEventListener("visibilitychange", this.#wake);
    this.#dark.removeEventListener("change", this.#recolour);
  }

  #set(change: Partial<Settings>): void {
    this.#settings = { ...this.#settings, ...change };
    saveSettings(this.#settings);
    this.#showSettings();
    this.refreshView();
  }

  #showSettings(): void {
    const { isRepeating, scale } = this.#settings;
    this.#bar.showSettings(isRepeating, scale);
  }

  readonly #recolour = (): void => {
    this.#layer.forgetColours();
    if (this.#scene) this.#bar.showRamp(this.#layer.ramp(this.#scene));
    this.refreshView();
  };

  // What there is to show

  #build(): void {
    const before = this.#scene;
    this.#scene = this.isOn ? this.#makeScene(before) : null;
    this.#bar.element.hidden = !this.isOn || !this.#hasRun;
    const { recording } = this.#scene ?? {};
    if (this.#scene && recording) {
      this.#bar.showRamp(this.#layer.ramp(this.#scene));
      const isInside = this.#time >= recording.start && this.#time <= recording.end;
      if (!isInside) this.#time = recording.start;
      this.#showReel(recording);
    } else {
      this.#layer.hide();
      this.#bar.showReason(this.#reason);
      if (before) this.#events.time(null);
    }
    this.refreshView();
    this.#events.values();
    this.#wake();
  }

  #makeScene(before: Scene | null): Scene | null {
    if (!this.#result || !this.#circuit) return null;
    const found = findCurrents(this.#result);
    if ("reason" in found) {
      this.#reason = found.reason;
      return null;
    }
    const { nets, names } = this.#circuit;
    const live = livePins(this.#circuit);
    const nodes = [...new Set(names.values())];
    const pins = live.map(({ terminals }) => terminals);
    const recording = new Recording(found.from, found.set, { pins, nodes, levels: levelsOf(this.#circuit) });
    // Statements may connect parts that the drawing does not have.
    const open = new Set(nets.filter((net) => !recording.isBalanced(pinsOfNet(net, live))));
    this.#unknown = [...open].filter((net) => !hasName(net)).map((net) => names.get(net) ?? "");
    return new Scene(this.#circuit, tracksOf(this.#circuit, open), recording, nodes, before);
  }

  get #usualRate(): number {
    const { recording } = this.#scene ?? {};
    if (!recording || recording.isSteady) return 1;
    return usualRate(recording.end - recording.start, recording.cycles);
  }

  /** What somebody chose, as long as the circuit is about as fast as it was then. */
  get #rate(): number {
    const { rate } = this.#settings;
    const usual = this.#usualRate;
    return rate && rate.usual === usual ? rate.rate : usual;
  }

  #showReel({ isSteady, volts }: Recording): void {
    const steps = this.#result?.points.length ?? 1;
    const label = this.#result?.points[0]?.label ?? "";
    const parts = [
      ...(isSteady ? ["Operating point"] : []),
      ...(steps > 1 ? [`${label}, first of ${steps} steps`] : []),
    ];
    const note = parts.join(". ");
    const at = this.#unknown.join(", ");
    const warning = at && `No charges at ${at}: not all currents there are known, as with parts in your statements, lines and digital parts. A label gives them a way out.`;
    this.#bar.showReel({ isSteady, volts, note, warning, rate: this.#rate, usualRate: this.#usualRate });
    this.#showSettings();
  }

  // Playing

  #play(isPlaying: boolean): void {
    const { recording } = this.#scene ?? {};
    if (isPlaying && recording && this.#time >= recording.end) this.#time = recording.start;
    this.#isPlaying = isPlaying;
    this.#wake();
    this.refreshView();
  }

  #seek(share: number): void {
    const { recording } = this.#scene ?? {};
    if (!recording) return;
    this.#time = recording.start + share * (recording.end - recording.start);
    this.refreshView();
  }

  /** Starts or stops the frames, as it should be now. */
  readonly #wake = (): void => {
    this.#bar.showPlaying(this.#isPlaying);
    const isVisible = this.#isInView && document.visibilityState !== "hidden" && !this.#isMoved;
    if (!this.#scene || !this.#isPlaying || !isVisible) return this.#stop();
    this.#frame ??= requestAnimationFrame(this.#tick);
  };

  #stop(): void {
    if (this.#frame !== null) cancelAnimationFrame(this.#frame);
    this.#frame = null;
    this.#last = null;
  }

  readonly #tick = (now: number): void => {
    this.#frame = requestAnimationFrame(this.#tick);
    const seconds = this.#last === null ? 0 : Math.min((now - this.#last) / 1000, LONGEST_FRAME);
    this.#last = now;
    this.#pass(seconds);
    this.#draw(seconds);
  };

  #pass(seconds: number): void {
    const { recording } = this.#scene ?? {};
    if (!recording || recording.isSteady) return;
    this.#time += seconds * this.#rate;
    if (this.#time < recording.end) return;
    if (this.#settings.isRepeating) {
      this.#time = recording.start;
    } else {
      this.#time = recording.end;
      this.#isPlaying = false;
      this.#wake();
    }
  }

  #draw(seconds = 0): void {
    const scene = this.#scene;
    if (!scene) return;
    if (this.#isMoved) return this.#layer.hide();
    const { power } = SCALES.find(({ name }) => name === this.#settings.scale) ?? SCALES[0];
    scene.advance(this.#time, seconds, power);
    this.#layer.draw(scene, this.#viewport.transform, this.#size());
    const { start, end, isSteady } = scene.recording;
    if (isSteady) return;
    const now = performance.now();
    if (!this.#isPlaying || now - this.#written > READABLE) {
      this.#written = now;
      this.#events.values();
    }
    this.#bar.showTime(this.#time, (this.#time - start) / (end - start), !this.#isPlaying);
    this.#events.time(this.#time);
  }
}
