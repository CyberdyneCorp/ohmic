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

class Workbench implements WorkbenchHandle {
  readonly #events = new Emitter<WorkbenchEvents>();
  readonly #options: WorkbenchOptions;
  readonly #root: HTMLElement;
  readonly #tabs = new Tabs("Circuit", { schematic: "Schematic", netlist: "Netlist" });
  readonly #readings = new Readings((place) => {
    this.#tabs.select("netlist");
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
    const screen = h("section", { class: "workbench-scope", "aria-label": "Oscilloscope" });
    const circuit = h("section", { class: "workbench-circuit", "aria-label": "Circuit" });
    circuit.append(this.#tabs.element, this.#notice);
    this.#root = h("div", { class: "workbench panel" }, circuit, screen, this.#readings.element);
    element.replaceChildren(this.#root);
    const schematic = emptySchematic();
    this.#schematic = options.mountSchematic(this.#tabs.panel("schematic"), { document: schematic });
    this.#editor = options.mountEditor(this.#tabs.panel("netlist"), { document: EMPTY_NETLIST });
    this.#scope = options.mountScope(screen, {});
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
    this.#tabs.select(circuit.kind);
    if (run) this.run();
  }

  run(): void {
    const netlist = this.#editor.getDocument();
    const fromDrawing = this.#drawn !== null;
    this.#editor.setRunning(true);
    this.#schematic.setOperatingPoint([]);
    const show = (result: SimulationResult) => {
      this.#scope.setResult(result);
      this.#readings.show(result);
      if (result.status === "running") return;
      this.#editor.setRunning(false);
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
    this.#root.remove();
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
