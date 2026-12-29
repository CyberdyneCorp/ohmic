/** A netlist in the text: it runs, can be changed, and shows its results below. */

import type { NetlistDocument, SimulationResult } from "../contracts";
import { h } from "../dom";
import type { Display } from "./display";
import { Editable } from "./editable";
import { changed } from "./lesson/change";
import type { Slide } from "./lesson/slide";
import type { LiveDrawing } from "./live-drawing";
import { Opening } from "./opening";
import { type Asker, loadTools, type Outcome, type Queue, type Run } from "./runs";

export const UNLOADED = "The simulator could not be downloaded. Check the connection, then press Run to try again.";
const LATE = "This simulation takes longer, so it stopped. Press Run to let it finish.";

/** Ctrl+Enter in a field runs what belongs to it. */
function onRunKey(figure: HTMLElement, run: () => void): void {
  figure.addEventListener("keydown", (event) => {
    if (event.key !== "Enter" || !(event.ctrlKey || event.metaKey)) return;
    event.preventDefault();
    run();
  });
}

/** A file, such as a model in Verilog-A, that netlists of the page read. */
export class Source {
  readonly name: string;
  readonly readers: Circuit[] = [];
  readonly block: Editable;

  constructor(figure: HTMLElement) {
    this.name = figure.dataset["file"] ?? "";
    this.block = new Editable(figure.querySelector("pre") as HTMLElement);
    this.block.onUndo = () => this.readers.forEach((reader) => reader.undone());
    const note = h("p", { class: "circuit-note" }, "Netlists on this page read this file.");
    figure.append(h("div", { class: "circuit-bar" }, this.block.change, this.block.undo, note));
    onRunKey(figure, () => void this.readers[0]?.run("reader"));
  }
}

/** A step of the text that changed the netlist. */
interface Step {
  /** The netlist is no longer as the step made it. */
  left(): void;
}

export class Circuit {
  readonly figure: HTMLElement;
  readonly #queue: Queue;
  readonly #notes: Promise<void> | undefined;
  readonly #sources: Source[];
  readonly #slides: Slide[] = [];
  readonly #deck: Editable;
  readonly #button = h("button", { class: "button button-run", type: "button" }, "Run");
  readonly #note = h("p", { class: "circuit-note", role: "status" });
  readonly #place = h("div", { class: "circuit-result", role: "group", "aria-label": "Result", hidden: true });
  #display: Display | null = null;
  #drawing: LiveDrawing | null = null;
  #run: Run | null = null;
  /** The netlist of the last simulation. */
  #ran = "";
  /** The result of the netlist as the page was written. */
  #written: SimulationResult | null = null;
  #step: { step: Step; before: string[] } | null = null;

  /** `notes` ends when the page has added its sliders. */
  constructor(figure: HTMLElement, sources: Source[], queue: Queue, notes?: Promise<void>) {
    this.#notes = notes;
    this.figure = figure;
    this.#sources = sources;
    this.#queue = queue;
    this.#deck = new Editable(figure.querySelector(".deck") as HTMLElement);
    const link = figure.querySelector("a") as HTMLAnchorElement;
    new Opening(link, () => ({ netlist: this.netlist, isChanged: this.#isChanged }), (text) => this.#say(text));
    link.before(this.#button, this.#deck.change, this.#deck.undo);
    link.after(this.#note);
    figure.append(this.#place);
    this.#button.addEventListener("click", () => this.#runOrStop());
    this.#deck.onText = () => this.#display?.refresh();
    this.#deck.onUndo = () => this.undone();
    onRunKey(figure, () => void this.run("reader"));
  }

  addSlide(slide: Slide): void {
    this.#slides.push(slide);
  }

  // The netlist

  get #blocks(): { name: string; block: Editable }[] {
    return [{ name: "", block: this.#deck }, ...this.#sources];
  }

  get #isChanged(): boolean {
    return this.#blocks.some(({ block }) => block.isChanged);
  }

  get title(): string {
    return this.#deck.original.split("\n", 1)[0]?.trim() ?? "";
  }

  get text(): string {
    return this.#deck.text;
  }

  set text(text: string) {
    this.#deck.text = text;
  }

  get netlist(): NetlistDocument {
    const files = Object.fromEntries(this.#sources.map(({ name, block }) => [name, block.text]));
    return { text: this.#deck.text, files };
  }

  /** The netlist of the page, with a change that its text asks for. */
  changed(change = ""): NetlistDocument {
    const files = Object.fromEntries(this.#sources.map(({ name, block }) => [name, block.original]));
    return changed({ text: this.#deck.original, files }, change);
  }

  /** Makes a change of the text, until `withdraw` or another change, also of a netlist that reads the same file. */
  apply(change: string, step: Step): void {
    for (const reader of [this, ...this.#sources.flatMap(({ readers }) => readers)]) reader.withdraw();
    const before = this.#blocks.map(({ block }) => block.text);
    const { text, files } = this.changed(change);
    this.#set([text, ...this.#sources.map(({ name }) => files[name] ?? "")]);
    this.#step = { step, before };
  }

  /** Takes the change of a step back, and what somebody typed before it is there again. */
  withdraw(): void {
    if (!this.#step) return;
    const { step, before } = this.#step;
    this.#step = null;
    this.#drop();
    this.#set(before);
    step.left();
    this.#showWritten();
  }

  #set(texts: string[]): void {
    this.#blocks.forEach(({ block }, index) => (block.text = texts[index] ?? ""));
  }

  /** Somebody took the changes of the netlist or of a file back. */
  undone(): void {
    const { step } = this.#step ?? {};
    this.#step = null;
    if (!this.isCurrent) this.#drop();
    step?.left();
    this.#showWritten();
  }

  /** The result of the page again, once its netlist is there again. */
  #showWritten(): void {
    if (this.#isChanged || this.#place.hidden) return;
    // Without it, what stands there would belong to another netlist.
    if (!this.#written) return void this.run("reader");
    this.#ran = this.#key;
    this.#show(this.#written, true);
  }

  // Simulations

  get #key(): string {
    return JSON.stringify(this.netlist);
  }

  /** Whether the last simulation had the netlist as it is now. */
  get isCurrent(): boolean {
    return this.#ran === this.#key;
  }

  get hasRun(): boolean {
    return this.#ran !== "";
  }

  /** The page wanted to run it, but it was not its turn yet. */
  giveUpWaiting(): void {
    if (this.#run?.isWaiting && this.#run.by === "page") this.#drop();
  }

  /** Ends a simulation that nobody wants any more, without a word. */
  #drop(): void {
    const run = this.#run;
    if (!run) return;
    this.#run = null;
    this.#ran = "";
    this.#display?.slides?.forget();
    this.#showState();
    run.stop();
  }

  #runOrStop(): void {
    if (this.#run?.by === "reader") this.#run.stop();
    else void this.run("reader");
  }

  async run(by: Asker): Promise<Outcome> {
    const own = this.#run;
    if (own && this.isCurrent) {
      // What the page began by itself is what somebody wants now.
      if (by === "reader") own.adopt();
      this.#showState();
      return own.ended;
    }
    own?.stop();
    const isWritten = !this.#isChanged;
    this.#ran = this.#key;
    const run = this.#queue.add({
      ...{ netlist: this.netlist, by, currents: "drawing" in this.figure.dataset },
      onBegin: () => {
        this.#display?.slides?.began(performance.now());
        this.#showState();
      },
      onUpdate: (result) => {
        if (run === this.#run && run.by === "reader") this.#display?.showProgress(result);
      },
    });
    this.#run = run;
    this.#display?.slides?.started();
    this.#showState();
    await this.#prepare();
    const outcome = await run.ended;
    if (isWritten) this.#keep(outcome.result);
    if (this.#run !== run) return outcome;
    this.#run = null;
    this.#showState();
    if (outcome.result) this.#show(outcome.result, run.by !== "reader");
    else this.#showFailure(outcome.reason);
    this.#display?.slides?.ended(performance.now());
    return outcome;
  }

  /** The result of the netlist as the page was written, or `null` if it has none. */
  async reference(): Promise<SimulationResult | null> {
    if (!this.#written && this.#run && this.#ran === JSON.stringify(this.changed())) {
      const run = this.#run;
      run.adopt();
      this.#showState();
      await run.ended;
    }
    if (this.#written) return this.#written;
    const currents = "drawing" in this.figure.dataset;
    const { result } = await this.#queue.add({ netlist: this.changed(), by: "reader", currents }).ended;
    this.#keep(result);
    return this.#written;
  }

  /** Some lessons have a netlist that fails, and its error is its result. */
  #keep(result: SimulationResult | null): void {
    if (result && ["done", "failed", "invalid"].includes(result.status)) this.#written = result;
  }

  // What the reader sees

  async #prepare(): Promise<void> {
    if (this.#display) return;
    const { Display } = await loadTools().catch(() => ({ Display: null }));
    await this.#notes;
    if (!Display || this.#display) return;
    this.#display = new Display(this.#place, this.#slides, this);
  }

  #show(result: SimulationResult, isQuiet: boolean): void {
    this.#place.hidden = false;
    this.#say("");
    this.#display?.show(result, this.#isChanged ? this.#written : null, isQuiet);
    void this.#showDrawing(result);
  }

  async #showDrawing(result: SimulationResult): Promise<void> {
    const { drawing } = this.figure.dataset;
    // Without voltages to show, as after .ac or an error, the drawing stays as it is.
    const hasVoltages = result.sets.some(({ name }) => name === "op" || name === "tran");
    if (!this.#drawing && !hasVoltages) return;
    const picture = drawing && document.querySelector<SVGSVGElement>(`svg[data-name="${drawing}"]`);
    if (!picture) return;
    const { text } = this;
    // The picture is there without it, so nobody needs to know when this does not load.
    const module = await import("./live-drawing").catch(() => null);
    if (module) this.#drawing ??= module.LiveDrawing.on(picture, drawing);
    this.#drawing?.show(result, text);
  }

  #showFailure(reason: "stopped" | "late" | "unloaded"): void {
    if (reason === "stopped") return this.#say("Stopped.");
    this.#say(reason === "late" ? LATE : UNLOADED);
  }

  #say(text: string): void {
    this.#note.textContent = text;
  }

  #showState(): void {
    const isReaders = this.#run?.by === "reader";
    this.#button.textContent = isReaders ? "Stop" : "Run";
    this.#button.classList.toggle("button-stop", isReaders);
    this.#button.classList.toggle("button-run", !isReaders);
    if (this.#run) this.#say(isReaders && this.#run.isWaiting ? "Runs after the simulation before it." : "");
  }
}
