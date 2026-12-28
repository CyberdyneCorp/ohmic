/** Voltages and moving charges on the drawing of a circuit in the text. */

import type { SimulationResult } from "../contracts";
import { h, svg } from "../dom";
import { Flow } from "../schematic/flow";
import { type Circuit, readCircuit } from "../schematic/model/netlist";
import { parseNumber } from "../schematic/model/numbers";
import { arrange } from "../schematic/view/arrange";
import { drawReading, writeValue } from "../schematic/view/parts";
import { UNIT } from "../schematic/view/symbols";
import { engineering } from "../units";
import { DRAWINGS } from "./drawings/circuits";
import type { Drawing } from "./drawings/drawing";
import { type Fit, fitOf, pinLabels } from "./drawings/same";
import "./live-drawing.css";

const OTHER = "The netlist is now another circuit than the drawing, so nothing moves here.";
const UNITS: Record<string, string> = { r: "Ω", c: "F", l: "H", v: "V", i: "A" };

export class LiveDrawing {
  readonly #drawing: Drawing;
  readonly #picture: SVGSVGElement;
  readonly #flow: Flow;
  readonly #plates = svg("g");
  readonly #note = h("p", { class: "circuit-note" });
  readonly #switch = h("button", { class: "button", type: "button" }, "Voltages and charges");
  /** What the drawing says in place of a value that is another one now. */
  readonly #captions: Map<SVGElement, string>;
  #circuit: Circuit | null = null;

  static on(picture: SVGSVGElement, name: string): LiveDrawing | null {
    const drawing = DRAWINGS.find(({ file }) => file === name);
    return drawing ? new LiveDrawing(picture, drawing) : null;
  }

  private constructor(picture: SVGSVGElement, drawing: Drawing) {
    this.#picture = picture;
    this.#drawing = drawing;
    const values = [...picture.querySelectorAll<SVGElement>("[data-part]")];
    this.#captions = new Map(values.map((element) => [element, element.textContent ?? ""]));
    const viewport = { transform: { x: 0, y: 0, scale: 1 } };
    const view = () => {
      const { viewBox, clientWidth: width, clientHeight: height } = picture;
      const { x, y, width: units } = viewBox.baseVal;
      const pixels = width / units;
      viewport.transform = { x: -x * pixels, y: -y * pixels, scale: UNIT * pixels };
      return { width, height };
    };
    this.#flow = new Flow(viewport, view, {
      turned: () => this.#showSwitch(),
      values: () => this.#showVoltages(),
      time: () => {},
    });
    this.#build(view);
  }

  #build(view: () => void): void {
    const { canvas, legend, bar } = this.#flow;
    const sheet = h("div", { class: "live-sheet" });
    this.#picture.replaceWith(sheet);
    this.#picture.append(this.#plates);
    sheet.append(this.#picture, canvas);
    this.#switch.addEventListener("click", () => this.#flow.toggle());
    const controls = h("div", { class: "live-bar" }, this.#switch, legend);
    sheet.after(h("div", { class: "live-controls", role: "group", "aria-label": "Drawing" }, controls, bar, this.#note));
    this.#flow.watch(sheet);
    new ResizeObserver(() => {
      view();
      this.#flow.refreshView();
    }).observe(this.#picture);
    view();
    this.#showSwitch();
  }

  /** `netlist` is the one that gave the result. */
  show(result: SimulationResult, netlist: string): void {
    const fit = fitOf(this.#drawing, netlist);
    this.#showValues(fit?.values ?? new Map());
    this.#note.textContent = noteOf(fit);
    this.#circuit = fit && circuitOf(this.#drawing, fit);
    if (this.#circuit) this.#flow.setCircuit(this.#circuit);
    this.#flow.setResult(fit ? result : null, fit ? undefined : OTHER);
  }

  #showSwitch(): void {
    this.#switch.setAttribute("aria-pressed", String(this.#flow.isOn));
  }

  #showValues(values: ReadonlyMap<string, string>): void {
    for (const [element, caption] of this.#captions) {
      const name = element.dataset["part"]?.toLowerCase() ?? "";
      const value = values.get(name);
      element.textContent = value === undefined ? caption : readable(value, name);
      element.classList.toggle("live-changed", value !== undefined);
    }
  }

  /** The voltages at the time of the picture. Their places stay as long as the circuit does. */
  #showVoltages(): void {
    const { valueOf, isOn } = this.#flow;
    const show = (signal: string) => {
      const value = signal.startsWith("v(") && isOn ? valueOf(signal) : null;
      return value ? engineering(value.value, value.unit, 3) : "";
    };
    const shown = [...this.#plates.querySelectorAll<SVGElement>("[data-signal]")];
    const texts = shown.map((element) => show(element.dataset["signal"] ?? ""));
    if (shown.length > 0 && !texts.includes("")) return shown.forEach((element, at) => writeValue(element, texts[at] ?? ""));
    const { readings } = this.#circuit ? arrange(this.#circuit, new Map(), show) : { readings: [] };
    this.#plates.replaceChildren(...readings.map(({ text, signal, ...at }) => drawReading(text, signal, at)));
  }
}

/** The drawing with the names that the nodes have in the netlist. */
function circuitOf({ document, blocks }: Drawing, { names, blocks: nodes }: Fit): Circuit {
  const labels = pinLabels(blocks, (block, pin) => nodes.get(block)?.[pin] ?? "");
  const circuit = readCircuit({ ...document, components: [...document.components, ...labels] });
  const own = new Map([...circuit.names].map(([net, name]) => [net, names.get(name.toLowerCase()) ?? name]));
  return { ...circuit, names: own };
}

function noteOf(fit: Fit | null): string {
  const parts = fit?.undrawn.map((name) => name.toUpperCase()) ?? [];
  return parts.length === 0 ? "" : `The drawing does not have ${parts.join(", ")}, but the simulation does.`;
}

/** A value as the drawings write it, such as `2 kΩ`. */
function readable(value: string, name: string): string {
  const number = parseNumber(value);
  if (number === null) return value;
  return engineering(number, UNITS[name.charAt(0)]).replace(/\.0+(?=\s)|(\.\d*[1-9])0+(?=\s)/, "$1");
}
