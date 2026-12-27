/** The schematic editor: a sheet, a bin of parts, and the values of the parts. */

import type {
  GeneratedNetlist,
  Mount,
  OperatingValue,
  SchematicDocument,
  SchematicEvents,
  SchematicHandle,
  SchematicOptions,
  SchematicProblem,
  SimulationResult,
} from "../contracts";
import { h } from "../dom";
import { Emitter } from "../emitter";
import { Flow } from "./flow";
import { bodyOf, contains } from "./model/geometry";
import { hitTest } from "./model/hit";
import { type Circuit, netlistOf, probedSignals, readCircuit } from "./model/netlist";
import { readFragment, withWaveform } from "./model/read";
import { Session, type Tool } from "./session";
import { newDraftId, saveDraft } from "./storage";
import { summaryOf } from "./model/sliders";
import { SliderPanel } from "./view/sliders";
import { createBin } from "./view/bin";
import { Canvas } from "./view/canvas";
import { createDrawings, createHelp } from "./view/dialogs";
import { Inspector } from "./view/inspector";
import { listenToKeys } from "./view/keyboard";
import { PointerInput } from "./view/pointer";
import { rove } from "./view/roving";
import type { Viewport } from "./view/viewport";
import { createToolbar, iconButton, type Toolbar } from "./view/toolbar";
import "./schematic.css";

export { SCHEMATIC_EXAMPLES } from "./examples";
export { CATALOGUE } from "./model/catalogue";
export { generateNetlist } from "./model/netlist";
export { parseSchematic, readSchematic } from "./model/read";
export { lastDrawing } from "./storage";

const SAVE_DELAY = 400;
const CLIPBOARD_MARK = "ohmic-schematic";
const REWIRES = "Here it would change what is connected.";
let sheets = 0;

export const mountSchematic: Mount<SchematicOptions, SchematicHandle> = (element, options) =>
  new SchematicEditor(element, options);

/** Older drawings have whole waveforms in the value of a source. */
const completed = (document: SchematicDocument): SchematicDocument => ({
  ...document,
  components: document.components.map(withWaveform),
});

class SchematicEditor implements SchematicHandle {
  readonly #events = new Emitter<SchematicEvents>();
  readonly #session: Session;
  readonly #canvas: Canvas;
  readonly #pointer: PointerInput;
  readonly #flow: Flow;
  readonly #toolbar: Toolbar;
  readonly #inspector: Inspector;
  readonly #sliders: SliderPanel;
  readonly #root: HTMLElement;
  readonly #hint = h("p", { class: "sch-hint", id: `sch-hint-${++sheets}` });
  readonly #news = h("p", { class: "visually-hidden", "aria-live": "polite" });
  readonly #resize: ResizeObserver;
  #circuit: Circuit;
  #netlist: GeneratedNetlist;
  #operating: OperatingValue[] = [];
  /** What probes show in a moving picture without an operating point. */
  #probed: OperatingValue[] = [];
  /** Whether the values on the sheet belong to a time of the moving picture. */
  #isTimed = false;
  /** From the simulator, about the drawing as it is now. */
  #reported: SchematicProblem[] = [];
  #draft = newDraftId();
  #timer: ReturnType<typeof setTimeout> | null = null;
  #frame: number | null = null;
  /** Where the drawing was after it was last fitted. While it is still there, it follows the size. */
  #fitted: Viewport["transform"] | null = null;
  #byKeyboard = false;

  constructor(element: HTMLElement, options: SchematicOptions) {
    this.#session = new Session(completed(options.document));
    this.#circuit = readCircuit(this.#session.document);
    this.#netlist = netlistOf(this.#circuit);
    this.#canvas = new Canvas(this.#hint.id);
    this.#inspector = new Inspector(this.#session);
    this.#sliders = new SliderPanel(this.#session);
    this.#pointer = new PointerInput(this.#canvas, this.#session, () => this.#editValues());
    const drawings = createDrawings({
      current: () => this.#session.document,
      open: (document) => this.#openByUser(document),
    });
    const help = createHelp();
    this.#flow = this.#createFlow();
    this.#toolbar = createToolbar(this.#session, this.#flow, () => drawings.show());
    this.#root = h(
      "div",
      { class: "sch" },
      this.#toolbar.element,
      this.#createBin(),
      h(
        "div",
        { class: "sch-sheet paper" },
        this.#canvas.element,
        this.#flow.bar,
        h("div", { class: "sch-foot" }, this.#hint, this.#sheetButtons(() => help.showModal())),
      ),
      this.#inspector.element,
      this.#news,
      drawings.element,
      help,
    );
    element.replaceChildren(this.#root);
    (options.sliders ?? this.#root).append(this.#sliders.element);
    listenToKeys(this.#canvas.element, this.#session, {
      run: () => this.#events.emit("run", undefined),
      help: () => help.showModal(),
      toggleCurrents: () => this.#flow.toggle(),
      fit: () => this.#fit(),
      zoom: (factor) => this.#zoom(factor),
      editValues: () => this.#editValues(),
      click: () => this.#clickAtCursor(),
      moved: () => this.#followCursor(),
      holdSpace: (held) => this.#pointer.holdSpace(held),
    });
    this.#listen();
    this.#resize = new ResizeObserver(() => {
      this.#fitAgain();
      this.#flow.refreshView();
    });
    this.#resize.observe(this.#canvas.element);
    window.addEventListener("pagehide", this.#saveNow);
    this.#fit();
    this.#refresh();
  }

  on<Name extends keyof SchematicEvents>(
    name: Name,
    listener: (event: SchematicEvents[Name]) => void,
  ): () => void {
    return this.#events.on(name, listener);
  }

  getDocument(): SchematicDocument {
    return this.#session.document;
  }

  setDocument(document: SchematicDocument): void {
    this.#saveNow();
    this.#draft = newDraftId();
    this.#forgetResults();
    this.#flow.forget();
    this.#session.open(completed(document));
    this.#read();
    this.#fit();
  }

  edit(document: SchematicDocument, { isOther = false } = {}): void {
    this.#session.edit(document);
    this.#session.select([]);
    if (isOther) this.#fit();
  }

  getNetlist(): GeneratedNetlist {
    return this.#netlist;
  }

  setOperatingPoint(values: OperatingValue[]): void {
    this.#operating = values;
    this.#refreshSoon();
  }

  showCurrents(result: SimulationResult | null, reason?: string): void {
    this.#flow.setResult(result, reason);
    this.#toolbar.refresh();
  }

  wantsCurrents(): boolean {
    return this.#flow.isOn;
  }

  setProblems(problems: SchematicProblem[]): void {
    this.#reported = problems;
    this.#refreshSoon();
  }

  reveal(component: string): void {
    this.#session.show(component);
    this.#canvas.element.focus({ preventScroll: true });
    this.#followCursor();
    this.#refresh();
    this.#inspector.element.scrollIntoView({ block: "nearest" });
  }

  describe(): string {
    return summaryOf(this.#session.document);
  }

  noteSliders(text: string): void {
    this.#sliders.note(text);
  }

  destroy(): void {
    this.#saveNow();
    window.removeEventListener("pagehide", this.#saveNow);
    this.#resize.disconnect();
    this.#flow.destroy();
    if (this.#frame !== null) cancelAnimationFrame(this.#frame);
    this.#events.clear();
    this.#session.events.clear();
    this.#root.remove();
    this.#sliders.element.remove();
  }

  #listen(): void {
    const { events } = this.#session;
    events.on("view", () => this.#refreshSoon());
    events.on("announce", (text) => {
      this.#news.textContent = text;
    });
    events.on("probe", (signal) => this.#events.emit("probe", { signal }));
    events.on("edit", () => {
      const { text } = this.#netlist;
      const { document, isSliding } = this.#session;
      // While a slider moves, the values stay until the next result comes, or they would flicker.
      if (!isSliding) this.#forgetResults();
      this.#read();
      // Parts that only moved still have the same currents.
      if (this.#netlist.text !== text && !isSliding) this.#flow.setResult(null);
      this.#saveSoon();
      this.#events.emit("change", { document, netlist: this.#netlist, isOther: false, isSliding });
    });
    events.on("slid", () => this.#events.emit("slid", undefined));
    for (const type of ["pointerdown", "pointermove"] as const) {
      this.#canvas.element.addEventListener(type, () => {
        this.#byKeyboard = false;
      });
    }
    for (const type of ["copy", "cut", "paste"] as const) {
      this.#canvas.element.addEventListener(type, (event) => this.#clipboard(event));
    }
  }

  // Files

  /** Opens a drawing that somebody chose here, so the page has to know. */
  #openByUser(document: SchematicDocument): void {
    this.setDocument(document);
    const { document: opened } = this.#session;
    this.#events.emit("change", { document: opened, netlist: this.#netlist, isOther: true, isSliding: false });
    this.#canvas.element.focus({ preventScroll: true });
  }

  #saveSoon(): void {
    if (this.#timer) clearTimeout(this.#timer);
    this.#timer = setTimeout(this.#saveNow, SAVE_DELAY);
  }

  /** Saves what was changed since the last time. */
  readonly #saveNow = (): void => {
    if (!this.#timer) return;
    clearTimeout(this.#timer);
    this.#timer = null;
    if (saveDraft(this.#draft, this.#session.document)) return;
    this.#news.textContent = "The browser does not let this page save the drawing";
  };

  #clipboard(event: ClipboardEvent): void {
    const { clipboardData } = event;
    if (!clipboardData) return;
    event.preventDefault();
    if (event.type === "paste") return this.#paste(clipboardData.getData("text/plain"));
    const fragment = this.#session.copy();
    if (fragment.components.length + fragment.wires.length === 0) return;
    clipboardData.setData("text/plain", JSON.stringify({ kind: CLIPBOARD_MARK, ...fragment }));
    if (event.type === "cut") this.#session.delete();
  }

  #paste(text: string): void {
    try {
      const data: unknown = JSON.parse(text);
      const isOurs = (data as { kind?: unknown } | null)?.kind === CLIPBOARD_MARK;
      if (isOurs) return this.#session.paste(readFragment(data));
    } catch {
      // Something else was copied. What was copied here is still there.
    }
    this.#session.paste();
  }

  // The view

  #createFlow(): Flow {
    const flow = new Flow(this.#canvas.viewport, () => this.#canvas.size, {
      turned: (isOn) => {
        // Whoever listens may give another reason.
        this.#events.emit("currents", { wanted: isOn });
        this.#news.textContent = flow.reason;
        this.#toolbar.refresh();
      },
      values: () => this.#showValues(),
      time: (time) => this.#events.emit("time", { time }),
    });
    flow.setCircuit(this.#circuit);
    this.#canvas.insert(flow.canvas);
    this.#canvas.element.append(flow.legend);
    this.#canvas.onView = () => flow.refreshView();
    flow.watch(this.#canvas.element);
    return flow;
  }

  /** The values at the time of the moving picture, or those of the operating point again. */
  #showValues(): void {
    const { isMoving, valueOf } = this.#flow;
    if (isMoving !== this.#isTimed) {
      this.#isTimed = isMoving;
      const values = isMoving ? probedSignals(this.#circuit).map(valueOf) : [];
      this.#probed = values.filter((value) => value !== null);
      this.#refreshSoon();
    } else if (isMoving) {
      this.#canvas.writeValues(valueOf);
    }
  }

  #createBin(): HTMLElement {
    return createBin({
      take: (kind) => {
        this.#session.take(kind);
        // With the keyboard, the part goes to the middle of the sheet.
        const { width, height } = this.#canvas.size;
        if (!this.#pointer.isOver)
          this.#session.pointAt(this.#canvas.viewport.toGrid(width / 2, height / 2));
        this.#byKeyboard = true;
        this.#canvas.element.focus({ preventScroll: true });
      },
      carry: (event) => {
        this.#pointer.isOver = this.#canvas.holds(event);
        this.#byKeyboard = false;
        if (this.#pointer.isOver) this.#session.pointAt(this.#canvas.locate(event));
        this.#refreshSoon();
      },
      release: (event) => {
        if (this.#canvas.holds(event)) this.#session.place();
        else this.#session.cancel();
      },
    });
  }

  #sheetButtons(showHelp: () => void): HTMLElement {
    const larger = iconButton("larger", "Larger", "+");
    const smaller = iconButton("smaller", "Smaller", "-");
    const fit = iconButton("fit", "Show all", "F");
    larger.addEventListener("click", () => this.#zoom(1.25));
    smaller.addEventListener("click", () => this.#zoom(0.8));
    fit.addEventListener("click", () => this.#fit());
    const help = iconButton("help", "Keys and help", "?");
    help.addEventListener("click", showHelp);
    const buttons = [larger, smaller, fit, help];
    const element = h("div", { class: "sch-zoom", role: "toolbar", "aria-label": "View" }, ...buttons);
    rove(element);
    return element;
  }

  #fit(): void {
    this.#canvas.fit(this.#circuit);
    this.#fitted = { ...this.#canvas.viewport.transform };
  }

  /** Fits again after a change of size, unless somebody moved or zoomed the drawing. */
  #fitAgain(): void {
    const { x, y, scale } = this.#canvas.viewport.transform;
    const { x: left, y: top, scale: size } = this.#fitted ?? { x, y, scale };
    if (x === left && y === top && scale === size) this.#fit();
  }

  #zoom(factor: number): void {
    const { width, height } = this.#canvas.size;
    this.#canvas.viewport.zoom(factor, width / 2, height / 2);
    this.#canvas.refreshView();
  }

  #followCursor(): void {
    this.#byKeyboard = true;
    const { width, height } = this.#canvas.size;
    this.#canvas.viewport.include(this.#session.cursor, width, height);
    this.#canvas.refreshView();
  }

  #editValues(): void {
    // The form of the part may not be there before the next frame.
    this.#refresh();
    this.#inspector.focus();
  }

  #clickAtCursor(): void {
    const session = this.#session;
    if (session.tool.kind === "place") return session.place();
    if (session.tool.kind === "wire") return session.fixWire();
    const hit = hitTest(session.document, session.cursor, 0.5);
    if (hit?.kind === "pin") {
      const at = hit.at;
      const part = session.document.components.find((one) => contains(bodyOf(one), at));
      return session.select(part ? [part.id] : []);
    }
    session.select(hit ? [hit.id] : []);
  }

  #forgetResults(): void {
    this.#operating = [];
    this.#reported = [];
  }

  /** What is wrong with the drawing, and what only the simulator noticed. */
  get #problems(): SchematicProblem[] {
    const { problems } = this.#netlist;
    const known = new Set(problems.map(({ component }) => component));
    return [...problems, ...this.#reported.filter(({ component }) => !known.has(component))];
  }

  #read(): void {
    this.#circuit = readCircuit(this.#session.document);
    this.#netlist = netlistOf(this.#circuit);
    this.#flow.setCircuit(this.#circuit);
  }

  #refreshSoon(): void {
    this.#frame ??= requestAnimationFrame(() => {
      this.#frame = null;
      this.#refresh();
    });
  }

  #refresh(): void {
    const session = this.#session;
    const isDragged = session.visible !== session.document;
    const circuit = isDragged ? readCircuit(session.visible) : this.#circuit;
    const problems = isDragged ? [] : this.#problems;
    this.#flow.setMoved(isDragged);
    const values = this.#operating.length > 0 ? this.#operating : this.#probed;
    this.#canvas.draw(circuit, problems, session.selection, values);
    if (this.#isTimed) this.#canvas.writeValues(this.#flow.valueOf);
    const { tool } = session;
    const isSeen = this.#pointer.isOver || this.#byKeyboard;
    this.#canvas.drawOverlay({
      ghost: isSeen ? session.ghost : null,
      wire: session.wire,
      box: this.#pointer.box,
      cursor: this.#byKeyboard || (tool.kind === "wire" && isSeen) ? session.cursor : null,
    });
    this.#canvas.element.dataset["tool"] = tool.kind;
    this.#toolbar.refresh();
    this.#inspector.refresh(this.#problems);
    this.#sliders.refresh();
    const hint = isDragged && session.rewires ? REWIRES : hintFor(tool, session.document);
    this.#hint.classList.toggle("warning", hint === REWIRES);
    if (this.#hint.textContent !== hint) this.#hint.textContent = hint;
  }
}

function hintFor(tool: Tool, { components }: SchematicDocument): string {
  switch (tool.kind) {
    case "place":
      return "Click where it goes. R turns it, Esc puts it away.";
    case "wire":
      return tool.from
        ? "Click at each corner, and end on a pin or wire. Esc cancels."
        : "Click or drag from where the wire starts.";
    case "area":
      return "Drag around what you want to select.";
    case "select":
      return components.length > 0
        ? "Drag from a pin to draw a wire."
        : "Take a part from above, or open an example under Drawings.";
  }
}
