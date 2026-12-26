/**
 * The bench: puts the schematic, the netlist and the oscilloscope side by side
 * and connects them with the simulator.
 *
 * The netlist is what runs. While it is as the drawing gave it, it follows the
 * drawing. Once somebody edits it, changes of the drawing no longer replace it
 * by themselves: a notice offers that instead, so no text is ever lost.
 */

import type {
  Circuit,
  EditorHandle,
  GeneratedNetlist,
  Mount,
  NetlistDocument,
  SchematicHandle,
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
import { Readings } from "./readings";
import { Tabs } from "./tabs";
import "./workbench.css";

/** Milliseconds without typing after which the netlist is checked. */
const CHECK_DELAY = 250;

export const mountWorkbench: Mount<WorkbenchOptions, WorkbenchHandle> = (element, options) =>
  new Workbench(element, options);

/** The circuit in tabs, beside the oscilloscope and above the readings. */
function simplePanes(root: HTMLElement): WorkbenchPanes {
  const tabs = new Tabs("Circuit", { schematic: "Schematic", netlist: "Netlist" });
  const circuit = h("section", { class: "workbench-circuit", "aria-label": "Circuit" }, tabs.element);
  const scope = h("section", { class: "workbench-scope", "aria-label": "Oscilloscope" });
  const readings = h("div", { class: "workbench-readings" });
  root.append(circuit, scope, readings);
  return {
    schematic: tabs.panel("schematic"),
    netlist: tabs.panel("netlist"),
    scope,
    readings,
    show: (name) => {
      if (name === "schematic" || name === "netlist") tabs.select(name);
    },
  };
}

class Workbench implements WorkbenchHandle {
  readonly #events = new Emitter<WorkbenchEvents>();
  readonly #options: WorkbenchOptions;
  readonly #root: HTMLElement;
  readonly #panes: WorkbenchPanes;
  readonly #readings = new Readings((place) => {
    this.#panes.show("netlist");
    this.#editor.reveal(place);
  });
  readonly #notice = h("div", { class: "workbench-notice", role: "status" });
  readonly #schematic: SchematicHandle;
  readonly #editor: EditorHandle;
  readonly #scope: ScopeHandle;
  /** The netlist that the drawing gave, while the text is still the same. */
  #drawn: string | null = null;
  #timer: ReturnType<typeof setTimeout> | null = null;

  constructor(element: HTMLElement, options: WorkbenchOptions) {
    this.#options = options;
    this.#root = h("div", { class: "workbench panel" });
    this.#panes = options.panes ?? simplePanes(this.#root);
    if (!options.panes) element.replaceChildren(this.#root);
    const drawing = h("div", { class: "workbench-drawing" });
    this.#panes.schematic.replaceChildren(this.#notice, drawing);
    this.#panes.readings.replaceChildren(this.#readings.element);
    this.#schematic = options.mountSchematic(drawing, { document: emptySchematic() });
    this.#editor = options.mountEditor(this.#panes.netlist, { document: EMPTY_NETLIST });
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
    if (this.#drawn !== null) {
      return { kind: "schematic", schematic: this.#schematic.getDocument() };
    }
    return { kind: "netlist", netlist: this.#editor.getDocument() };
  }

  getNetlist(): NetlistDocument {
    return this.#editor.getDocument();
  }

  open(circuit: Circuit, { run = false } = {}): void {
    this.stop();
    this.#scope.setResult(null);
    this.#readings.clear();
    if (circuit.kind === "schematic") {
      this.#schematic.setDocument(circuit.schematic);
      this.#takeDrawing(this.#schematic.getNetlist());
    } else {
      this.#schematic.setDocument(emptySchematic());
      this.#drawn = null;
      this.#setNetlist(circuit.netlist);
    }
    this.#notice.replaceChildren();
    this.#panes.show(circuit.kind);
    if (run) this.run();
  }

  run(): void {
    // The end of the simulation before must not look like the end of this one.
    this.stop();
    const netlist = this.#editor.getDocument();
    const fromDrawing = this.#drawn !== null;
    this.#setRunning(true);
    this.#schematic.setOperatingPoint([]);
    const show = (result: SimulationResult) => {
      this.#scope.setResult(result);
      this.#readings.show(result);
      if (result.status === "running") return;
      this.#setRunning(false);
      this.#editor.setDiagnostics(result.diagnostics);
      if (fromDrawing) this.#schematic.setOperatingPoint(operatingPoint(result));
      this.#events.emit("result", result);
    };
    void this.#options.simulator.run({ netlist }, show);
  }

  stop(): void {
    this.#options.simulator.stop();
  }

  destroy(): void {
    this.stop();
    if (this.#timer) clearTimeout(this.#timer);
    for (const part of [this.#schematic, this.#editor, this.#scope]) part.destroy();
    this.#events.clear();
    this.#notice.remove();
    this.#readings.element.remove();
    this.#root.remove();
  }

  #setRunning(running: boolean): void {
    this.#editor.setRunning(running);
    this.#events.emit("running", running);
  }

  #connect(): void {
    this.#editor.on("change", (netlist) => {
      if (netlist.text !== this.#drawn) this.#drawn = null;
      this.#checkSoon();
      this.#events.emit("change", this.getCircuit());
    });
    this.#editor.on("run", () => this.run());
    this.#editor.on("stop", () => this.stop());
    this.#schematic.on("run", () => this.run());
    this.#schematic.on("probe", ({ signal }) => this.#scope.showSignal(signal));
    this.#schematic.on("change", ({ netlist }) => {
      if (this.#drawn === null) return this.#offer(netlist);
      this.#takeDrawing(netlist);
      this.#events.emit("change", this.getCircuit());
    });
  }

  #takeDrawing(netlist: GeneratedNetlist): void {
    this.#drawn = netlist.text;
    this.#setNetlist({ text: netlist.text, files: this.#editor.getDocument().files });
    this.#notice.replaceChildren(
      ...netlist.problems.map(({ severity, message }) => h("p", { class: severity }, message)),
    );
  }

  /** Asks before the drawing replaces a netlist that somebody edited. */
  #offer(netlist: GeneratedNetlist): void {
    const replace = h("button", { class: "button", type: "button" }, "Use the drawing");
    replace.addEventListener("click", () => {
      this.#takeDrawing(netlist);
      this.#events.emit("change", this.getCircuit());
    });
    const text = "The netlist was edited by hand, so it no longer follows the drawing.";
    this.#notice.replaceChildren(h("p", {}, text), replace);
  }

  #setNetlist(netlist: NetlistDocument): void {
    this.#editor.setDocument(netlist);
    this.#checkSoon();
  }

  #checkSoon(): void {
    if (this.#timer) clearTimeout(this.#timer);
    this.#timer = setTimeout(async () => {
      const netlist = this.#editor.getDocument();
      const report = await this.#options.simulator.check({ netlist });
      // The text may have changed since, and the places with it.
      if (report && this.#editor.getDocument().text === netlist.text) {
        this.#editor.setReport(report);
      }
    }, CHECK_DELAY);
  }
}
