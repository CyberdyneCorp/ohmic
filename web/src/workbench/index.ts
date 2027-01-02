/**
 * The bench: connects the schematic, the netlist, the oscilloscope and the
 * readings with the simulator.
 *
 * The netlist is what runs. It follows the drawing while its text is the one
 * that the drawing gives. Once somebody edits it, changes of the drawing no
 * longer replace it. Notes offer the two ways back: to draw the text, or to use
 * the text of the drawing again.
 */

import type {
  BenchStatus,
  CheckReport,
  Circuit,
  Diagnostic,
  EditorHandle,
  GeneratedNetlist,
  NetlistDocument,
  Place,
  RunOptions,
  SchematicDocument,
  SchematicEvents,
  SchematicHandle,
  SchematicProblem,
  ScopeHandle,
  SimulationResult,
  WorkbenchEvents,
  WorkbenchHandle,
  WorkbenchOptions,
  WorkbenchPanes,
} from "../contracts";
import { EMPTY_NETLIST, emptySchematic, operatingPoint } from "../contracts";
import { h } from "../dom";
import { Emitter } from "../emitter";
import { Live } from "./live";
import { type Link, Readings } from "./readings";
import { Slides } from "./slides";
import { statusOf } from "./status";
import "./workbench.css";

/** Milliseconds without a change after which the netlist is checked, and run again. */
const CHECK_DELAY = 300;
/** Milliseconds for which a simulation that started by itself leaves the old results. */
const QUIET = 300;

/** What the notes say, above the drawing and above the netlist. */
type Notes = [drawing: string, netlist: string];
const FOLLOWS: Notes = ["", "This text comes from the drawing. After an edit here, the drawing can follow the text."];
const APART: Notes = [
  "The netlist was edited by hand, and it runs instead of this drawing.",
  "Edited by hand. This text runs, and the drawing does not show the edits.",
];
const ALONE: Notes = ["This circuit is a netlist without a drawing.", "This netlist has no drawing yet."];

/** A netlist that became a drawing. */
interface Source {
  netlist: NetlistDocument;
  isEdited: boolean;
  before: SchematicDocument;
  after: SchematicDocument;
}

interface Start {
  /** Nobody asked for it. */
  isByItself?: boolean;
  /** For a value of a slider, which leaves the scales of the scope as they are. */
  isSlide?: boolean;
  /** Milliseconds after which it is stopped. */
  atMost?: number | undefined;
}

const BY_HAND = "The netlist does not come from this drawing, so its currents may not fit.";

/** Unlike the other parts, it fills several places: the panes in its options. */
export const mountWorkbench = (options: WorkbenchOptions): WorkbenchHandle => new Workbench(options);

class Workbench implements WorkbenchHandle {
  readonly #events = new Emitter<WorkbenchEvents>();
  readonly #options: WorkbenchOptions;
  readonly #panes: WorkbenchPanes;
  readonly #readings = new Readings((place) => this.#linksTo(place));
  readonly #drawingNote = h("div", { class: "workbench-note", role: "status", tabindex: "-1" });
  readonly #netlistNote = h("div", { class: "workbench-note", role: "status", tabindex: "-1" });
  readonly #schematic: SchematicHandle;
  readonly #editor: EditorHandle;
  readonly #scope: ScopeHandle;
  readonly #live = new Live();
  readonly #slides = new Slides({
    start: () => this.#start({ isByItself: true, isSlide: true }),
    isCurrent: () => this.#ran === this.#version,
    note: (text) => this.#schematic.noteSliders(text),
  });

  /** Whether the netlist is the one of the drawing. */
  #follows = false;
  /** The files that the drawing gave with its netlist. */
  #ownFiles: Record<string, string> = {};
  /** Whether somebody changed the netlist by hand. */
  #isEdited = false;
  /** The text that was drawn last, for those who undo that. */
  #source: Source | null = null;
  /** Counts the changes of the netlist and its files. */
  #version = 0;
  /** The version that ran last, and its simulation. */
  #ran = -1;
  #run = 0;
  #isRunning = false;
  /** Whether nobody asked for the simulation that is under way. */
  #isByItself = false;
  /** Whether the last simulation was asked for the currents of the drawing. */
  #hasCurrents = false;
  /** Whether the drawing was told that the netlist is another one. */
  #isApart = false;
  #result: SimulationResult | null = null;
  /** What the last check said, and about which version. */
  #checked: { version: number; report: CheckReport } | null = null;
  /** How the last simulation ended. */
  #last: BenchStatus | null = null;
  #timer: ReturnType<typeof setTimeout> | null = null;
  #limit: ReturnType<typeof setTimeout> | null = null;

  constructor(options: WorkbenchOptions) {
    this.#options = options;
    this.#panes = options.panes;
    const drawing = h("div", { class: "workbench-part" });
    const netlist = h("div", { class: "workbench-part" });
    this.#panes.schematic.replaceChildren(this.#drawingNote, drawing);
    this.#panes.netlist.replaceChildren(this.#netlistNote, netlist);
    this.#panes.readings.replaceChildren(this.#readings.element);
    this.#schematic = options.mountSchematic(drawing, { document: emptySchematic(), sliders: this.#panes.sliders });
    this.#editor = options.mountEditor(netlist, { document: EMPTY_NETLIST });
    this.#scope = options.mountScope(this.#panes.scope, {});
    this.#connect();
  }

  on<Name extends keyof WorkbenchEvents>(
    name: Name,
    listener: (event: WorkbenchEvents[Name]) => void,
  ): () => void {
    return this.#events.on(name, listener);
  }

  getCircuit(): Circuit {
    const schematic = this.#schematic.getDocument();
    const netlist = this.#editor.getDocument();
    if (this.#follows) return { kind: "schematic", schematic, files: this.#otherFiles(netlist) };
    const circuit: Circuit = { kind: "netlist", netlist };
    if (this.#isEdited) circuit.isEdited = true;
    return this.#hasDrawing ? { ...circuit, schematic } : circuit;
  }

  getNetlist(): NetlistDocument {
    return this.#editor.getDocument();
  }

  hasEdits(): boolean {
    return this.#isEdited;
  }

  open(circuit: Circuit, { run = false, ...options }: { run?: boolean } & RunOptions = {}): void {
    this.#clear();
    this.#source = null;
    this.#schematic.setDocument(circuit.schematic ?? emptySchematic());
    if (circuit.kind === "schematic") {
      this.#follow(this.#schematic.getNetlist(), circuit.files ?? {});
    } else {
      this.#follows = false;
      this.#ownFiles = {};
      this.#isEdited = circuit.isEdited ?? false;
      this.#setNetlist(circuit.netlist);
    }
    this.#showNotes();
    this.#panes.show(circuit.kind);
    if (run) this.run(options);
  }

  run({ atMost }: RunOptions = {}): void {
    this.#events.emit("run", null);
    // What began by itself a moment ago is what somebody wants now.
    const isUnderWay = this.#isRunning && this.#isByItself && this.#ran === this.#version;
    if (!isUnderWay) return this.#start({ atMost });
    this.#isByItself = false;
    this.#say(this.#running);
  }

  #stopLate(atMost: number): void {
    this.stop();
    this.#say({ state: "ready", text: `Stopped after ${atMost / 1000} s. Press Run to let it finish.` });
  }

  stop(): void {
    this.#live.halt();
    this.#slides.forget();
    this.#options.simulator.stop();
  }

  setLive(isLive: boolean): void {
    this.#live.isOn = isLive;
    if (isLive && this.#ran !== this.#version) this.#checkSoon();
  }

  destroy(): void {
    this.stop();
    for (const timer of [this.#timer, this.#limit]) if (timer) clearTimeout(timer);
    for (const part of [this.#schematic, this.#editor, this.#scope]) part.destroy();
    this.#events.clear();
    const { schematic, netlist, readings } = this.#panes;
    for (const pane of [schematic, netlist, readings]) pane.replaceChildren();
  }

  #connect(): void {
    this.#editor.on("change", (netlist) => this.#edited(netlist));
    this.#editor.on("run", () => this.run());
    this.#schematic.on("run", () => this.run());
    this.#schematic.on("probe", ({ signal }) => this.#scope.showSignal(signal));
    this.#schematic.on("change", (change) => this.#drawn(change));
    this.#schematic.on("slid", () => this.#letGo());
    this.#schematic.on("currents", () => this.#showCurrents());
    this.#schematic.on("time", ({ time }) => this.#scope.showTime(time));
  }

  // The drawing and the netlist

  get #hasDrawing(): boolean {
    return this.#schematic.getDocument().components.length > 0;
  }

  #edited(netlist: NetlistDocument): void {
    // Undoing every edit makes it follow the drawing again.
    const { text, files } = this.#schematic.getNetlist();
    const hasFiles = Object.entries(files).every(([name, own]) => netlist.files[name] === own);
    this.#follows = this.#hasDrawing && netlist.text === text && hasFiles;
    if (this.#follows) this.#ownFiles = files;
    this.#isEdited = !this.#follows || Object.keys(this.#otherFiles(netlist)).length > 0;
    this.#changed();
  }

  #drawn({ document, netlist, isOther, isSliding }: SchematicEvents["change"]): void {
    if (isSliding && this.#follows) return this.#slide(netlist);
    if (this.#comesBack(document)) return;
    if (this.#follows || (isOther && !this.#isEdited)) {
      if (isOther) this.#clear();
      this.#follow(netlist, isOther ? {} : this.#otherFiles());
    }
    this.#showNotes();
    this.#events.emit("change", this.getCircuit());
  }

  /** Takes over a value from a moving slider, and simulates at once. */
  #slide(netlist: GeneratedNetlist): void {
    this.#take(netlist, this.#otherFiles());
    this.#events.emit("change", this.getCircuit());
    if (!this.#live.isOn) return;
    this.#scope.holdScales(true);
    this.#slides.moved(performance.now());
  }

  #letGo(): void {
    if (!this.#slides.isHeld) return;
    this.#slides.letGo(performance.now());
    if (!this.#isRunning && this.#ran === this.#version && this.#last) this.#say(this.#last);
  }

  #changed(): void {
    this.#version++;
    this.#showCurrents();
    this.#showNotes();
    this.#checkSoon();
    this.#events.emit("change", this.getCircuit());
  }

  /** Files that somebody added to the netlist, and not the drawing. */
  #otherFiles({ files } = this.#editor.getDocument()): Record<string, string> {
    return Object.fromEntries(Object.entries(files).filter(([name]) => !Object.hasOwn(this.#ownFiles, name)));
  }

  /** Puts the netlist of the drawing, with its files and others, into the editor. */
  #take({ text, files }: GeneratedNetlist, others: Record<string, string>): void {
    this.#ownFiles = files;
    this.#setNetlist({ text, files: { ...others, ...files } });
  }

  #follow(netlist: GeneratedNetlist, others: Record<string, string>): void {
    this.#follows = true;
    this.#isEdited = false;
    this.#take(netlist, others);
    this.#showCurrents();
  }

  #setNetlist(netlist: NetlistDocument): void {
    this.#editor.setDocument(netlist);
    this.#version++;
    this.#checkSoon();
  }

  // From the netlist to the drawing

  /** Makes the drawing show the netlist. */
  async #drawNetlist(): Promise<void> {
    const version = this.#version;
    const [netlist, old] = [this.#editor.getDocument(), this.#schematic.getDocument()];
    // The buttons go away, and the focus must not go with them.
    const note = this.#drawingNote.contains(document.activeElement) ? this.#drawingNote : this.#netlistNote;
    this.#noteBoth("Drawing the netlist");
    this.#focusOn(note);
    const drawing = await this.#options.drawNetlist({ netlist, old });
    if (!drawing) return;
    // Somebody went on with one of the two.
    if (version !== this.#version || old !== this.#schematic.getDocument()) return this.#showNotes();
    if (!drawing.document) {
      this.#refuse(drawing.diagnostics);
      return this.#focusOn(note);
    }
    this.#source = { netlist, isEdited: this.#isEdited, before: old, after: drawing.document };
    this.#schematic.edit(drawing.document, { isOther: !drawing.isChange });
    this.#panes.show("schematic");
    this.#tellDrawn(drawing.notes);
  }

  /** An error in the netlist is told like one from a check, and the drawing stays. */
  #refuse(diagnostics: Diagnostic[]): void {
    this.#editor.setDiagnostics(diagnostics);
    this.#readings.showMessages(diagnostics);
    const count = diagnostics.filter(({ severity }) => severity === "error").length;
    this.#say({ state: "error", text: count === 1 ? "1 error" : `${count} errors` });
    this.#showNotes();
    const [first] = diagnostics.filter(({ severity }) => severity === "error");
    const where = first?.place ? ` in line ${first.place.line}` : "";
    const why = `Not drawn, because of an error${where}: ${first?.message ?? ""}. The drawing is as before.`;
    for (const note of [this.#drawingNote, this.#netlistNote]) note.prepend(h("p", { class: "error" }, why));
  }

  /** Notices that a drawing of the netlist was made, undone or done again. */
  #comesBack(document: SchematicDocument): boolean {
    const source = this.#source;
    if (!source) return false;
    const { netlist, isEdited, before, after } = source;
    const isSource = this.#editor.getDocument().text === netlist.text;
    if (document === after && !this.#follows && isSource) {
      this.#follow(this.#schematic.getNetlist(), netlist.files);
    } else if (document === before && this.#follows) {
      this.#follows = false;
      this.#ownFiles = {};
      this.#isEdited = isEdited;
      this.#setNetlist(netlist);
    } else {
      return false;
    }
    this.#showNotes();
    this.#events.emit("change", this.getCircuit());
    return true;
  }

  #tellDrawn(notes: string[]): void {
    const done = "Drawn from the netlist. Undo brings back the drawing and the text from before.";
    const list = notes.length > 0 ? [h("ul", {}, ...notes.map((note) => h("li", {}, note)))] : [];
    this.#drawingNote.replaceChildren(h("p", {}, done), ...list);
    this.#focusOn(this.#drawingNote);
  }

  /** Moves the focus to a note, unless somebody took it to another part of the page. */
  #focusOn(note: HTMLElement): void {
    const active = document.activeElement;
    const isFree = [this.#drawingNote, this.#netlistNote].some((one) => one.contains(active));
    if (isFree || active === null || active === document.body) note.focus();
  }

  // The notes above the drawing and the netlist

  #noteBoth(text: string): void {
    for (const note of [this.#drawingNote, this.#netlistNote]) note.replaceChildren(h("p", {}, text));
  }

  /** Says which of the two counts, and offers what brings them together. */
  #showNotes(): void {
    const [drawing, netlist] = this.#follows ? FOLLOWS : this.#hasDrawing ? APART : ALONE;
    const isEmpty = !this.#follows && this.#editor.getDocument().text.trim() === "";
    const buttons = () => (this.#follows || isEmpty ? [] : this.#offers());
    const words = (text: string) => (text === "" || isEmpty ? [] : [h("p", {}, text)]);
    this.#drawingNote.replaceChildren(...words(drawing), ...(drawing === "" ? [] : buttons()));
    this.#netlistNote.replaceChildren(...words(netlist), ...buttons());
  }

  #offers(): HTMLElement[] {
    const draw = h("button", { class: "button", type: "button" }, "Draw it");
    draw.title = "Makes a drawing of the netlist";
    draw.addEventListener("click", () => void this.#drawNetlist());
    if (!this.#hasDrawing) return [draw];
    const use = h("button", { class: "button", type: "button" }, "Use the drawing");
    use.title = "Replaces the netlist by that of the drawing";
    use.addEventListener("click", () => {
      this.#follow(this.#schematic.getNetlist(), this.#otherFiles());
      this.#showNotes();
      this.#events.emit("change", this.getCircuit());
      const kept = h("p", {}, "The drawing gives the netlist again. Your text is kept: see File, Restore.");
      this.#netlistNote.replaceChildren(kept);
    });
    return [draw, use];
  }

  // Checking and running

  /** Forgets everything about the circuit before. */
  #clear(): void {
    this.#run++;
    this.stop();
    this.#isRunning = false;
    this.#result = null;
    this.#last = null;
    this.#scope.setResult(null);
    this.#readings.clear();
    this.#say({ state: "ready", text: "Ready" });
  }

  #checkSoon(): void {
    if (this.#timer) clearTimeout(this.#timer);
    this.#timer = setTimeout(() => void this.#check(), CHECK_DELAY);
  }

  async #check(): Promise<void> {
    const version = this.#version;
    const checked = await this.#options.simulator.check({ netlist: this.#editor.getDocument() });
    // The text may have changed since, and the places with it.
    if (!checked || version !== this.#version) return;
    const report = this.#isBlank ? { ...checked, diagnostics: [] } : checked;
    this.#editor.setReport(report);
    this.#checked = { version, report };
    // A result that belongs to this text says more.
    if (version === this.#ran) return;
    this.#showProblems(report.diagnostics);
    this.#readings.showMessages(report.diagnostics, report.notes);
    if (this.#slides.isBusy) return;
    if (report.runnable && this.#live.isDue(performance.now())) this.#start({ isByItself: true });
    else this.#sayChanged(report);
  }

  /** Whether there is only an empty sheet. That is a start, and no mistake. */
  get #isBlank(): boolean {
    const { components, directives } = this.#schematic.getDocument();
    return this.#follows && components.length === 0 && directives.trim() === "";
  }

  #sayChanged({ diagnostics, runnable }: CheckReport): void {
    if (this.#isRunning) return;
    if (this.#isBlank) return this.#say({ state: "ready", text: "Empty drawing" });
    const errors = diagnostics.filter(({ severity }) => severity === "error").length;
    if (errors > 0) this.#say({ state: "error", text: errors === 1 ? "1 error" : `${errors} errors` });
    else if (this.#result) this.#say({ state: "changed", text: "Changed. Press Run." });
    else this.#say({ state: "ready", text: runnable ? "Ready" : "No analysis yet" });
  }

  get #running(): BenchStatus {
    return { state: "running", text: "Running", ...(this.#isByItself && { isByItself: true }) };
  }

  #start({ isByItself = false, isSlide = false, atMost }: Start): void {
    if (this.#limit) clearTimeout(this.#limit);
    // The end of the simulation before must not look like the end of this one.
    const run = ++this.#run;
    /** `null` until the simulator is loaded. */
    let start: number | null = null;
    const name = this.#follows ? this.#schematic.describe() : "";
    this.#options.simulator.stop();
    if (!isSlide && (!isByItself || this.#ran !== this.#version)) this.#scope.holdScales(false);
    this.#ran = this.#version;
    this.#live.started();
    this.#slides.started();
    this.#isRunning = true;
    this.#isByItself = isByItself;
    this.#editor.setRunning(true);
    if (!isByItself) this.#say(this.#running);
    const begin = () => {
      if (run !== this.#run) return;
      start = performance.now();
      this.#live.began(start);
      this.#slides.began(start);
      if (atMost !== undefined) this.#limit = setTimeout(() => this.#stopLate(atMost), atMost);
    };
    const show = (result: SimulationResult) => {
      if (run !== this.#run) return;
      const time = start === null ? 0 : performance.now() - start;
      if (result.status !== "running") return this.#finish(result, time, name);
      if (this.#isByItself && (time < QUIET || this.#slides.isHeld)) return;
      this.#say(this.#running);
      this.#scope.setResult(result, name);
      this.#readings.show(result);
    };
    const currents = this.#follows && this.#schematic.wantsCurrents();
    this.#hasCurrents = currents;
    void this.#options.simulator.run({ netlist: this.#editor.getDocument(), currents }, show, begin);
  }

  #finish(result: SimulationResult, time: number, name: string): void {
    if (this.#limit) clearTimeout(this.#limit);
    this.#live.ended(performance.now());
    this.#isRunning = false;
    this.#scope.setResult(result, name);
    for (const signal of newlyRequested(result, this.#result)) this.#scope.showSignal(signal);
    this.#result = result;
    this.#editor.setRunning(false);
    this.#editor.setDiagnostics(result.diagnostics);
    const isCurrent = this.#ran === this.#version;
    // Between two values of a slider, nothing on the sheet may go away.
    const isClose = isCurrent || this.#slides.isHeld;
    this.#readings.show(result);
    if (isCurrent) this.#showProblems(result.diagnostics);
    if (isClose && this.#follows) this.#schematic.setOperatingPoint(operatingPoint(result));
    this.#showCurrents(isClose);
    this.#last = statusOf(result, time);
    // Said once at the end, and not for every value on the way.
    if (!this.#slides.isHeld) this.#sayEnded(isCurrent, this.#last);
    this.#slides.ended(performance.now());
    this.#events.emit("result", result);
  }

  /** A result of an older circuit must not hide what is wrong with the present one. */
  #sayEnded(isCurrent: boolean, ended: BenchStatus): void {
    if (isCurrent) return this.#say(ended);
    if (this.#checked?.version !== this.#version) return this.#say({ state: "changed", text: "Changed. Press Run." });
    const { report } = this.#checked;
    this.#readings.showMessages(report.diagnostics, report.notes);
    this.#sayChanged(report);
  }

  /** Moves charges in the drawing, while the last result is one of it. */
  #showCurrents(isClose = this.#ran === this.#version): void {
    const wasApart = this.#isApart;
    this.#isApart = !this.#follows;
    if (this.#isApart) return this.#schematic.showCurrents(null, BY_HAND);
    if (wasApart) this.#schematic.showCurrents(null);
    const result = this.#result;
    if (!result || this.#isRunning || !isClose) return;
    this.#schematic.showCurrents(result);
    const isMissing = this.#schematic.wantsCurrents() && !this.#hasCurrents;
    const isMoving = result.analyses.some(({ name }) => name === "tran" || name === "op");
    if (!isMissing || !isMoving || result.status !== "done") return;
    // A long simulation is not worth losing: it starts again only with Run.
    if (!this.#live.isQuick(performance.now())) return;
    this.#schematic.showCurrents(null, "Waiting for the currents.");
    this.#start({ isByItself: true });
  }

  #say(status: BenchStatus): void {
    this.#events.emit("status", status);
  }

  // From messages to what they are about

  /** The component that wrote the line of a message, while the netlist follows the drawing. */
  #componentAt(place: Place | null): string | null {
    if (!this.#follows || !place || place.file !== null) return null;
    return this.#schematic.getNetlist().origins[place.line - 1] ?? null;
  }

  #showProblems(diagnostics: Diagnostic[]): void {
    const problems = diagnostics.flatMap(({ severity, message, place }): SchematicProblem[] => {
      const component = this.#componentAt(place);
      return component === null ? [] : [{ severity, message, component }];
    });
    this.#schematic.setProblems(problems);
  }

  #linksTo(place: Place): Link[] {
    const where = `${place.file ? `${place.file}, line` : "Line"} ${place.line}`;
    const line: Link = {
      text: where,
      follow: () => {
        this.#panes.show("netlist");
        this.#editor.reveal(place);
      },
    };
    const id = this.#componentAt(place);
    const component = this.#schematic.getDocument().components.find((one) => one.id === id);
    if (!component) return [line];
    const follow = () => {
      this.#panes.show("schematic");
      this.#schematic.reveal(component.id);
    };
    return [{ text: component.name, follow }, line];
  }
}

/** Signals that a probe or `.save` asks for since the last result. */
function newlyRequested(result: SimulationResult, before: SimulationResult | null): string[] {
  if (!before) return [];
  const names = ({ sets }: SimulationResult) =>
    new Set(sets.flatMap(({ waves }) => waves.filter(({ requested }) => requested).map(({ name }) => name)));
  const known = names(before);
  return [...names(result)].filter((name) => !known.has(name));
}
