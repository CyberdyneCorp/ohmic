/** The sheet: shows a drawing with its marks, and turns pixels into grid steps. */

import type { GridPoint, OperatingValue, SchematicProblem } from "../../contracts";
import { h, svg } from "../../dom";
import { engineering } from "../../units";
import { findJunctions } from "../model/connectivity";
import { boxOf, type Fragment } from "../model/edit";
import { type Box, joinBoxes } from "../model/geometry";
import { elementName } from "../model/names";
import { type Circuit, probedSignals } from "../model/netlist";
import type { Piece } from "../model/wires";
import { drawComponent, drawFrame, drawProblem, drawReading, drawWire, wordsAround } from "./parts";
import { UNIT } from "./symbols";
import { Viewport } from "./viewport";

/** What lies over the drawing while somebody works on it. */
export interface Overlay {
  ghost?: Fragment | null;
  wire?: Piece[];
  box?: Box | null;
  cursor?: GridPoint | null;
}

const NODE_READINGS = 40;
/** In grid steps, near enough to leave room. */
const LETTER_WIDTH = 0.62;
let patterns = 0;

export class Canvas {
  readonly element: HTMLElement;
  readonly viewport = new Viewport();
  readonly #svg = svg("svg", { "aria-hidden": "true", focusable: "false" });
  readonly #pattern: SVGPatternElement;
  readonly #world = svg("g");
  readonly #drawing = svg("g");
  readonly #overlay = svg("g");

  constructor(hint: string) {
    const id = `sch-grid-${++patterns}`;
    this.#pattern = svg(
      "pattern",
      { id, patternUnits: "userSpaceOnUse", width: 50, height: 50 },
      svg("path", {
        class: "sch-grid-fine",
        d: "M10 0V50M20 0V50M30 0V50M40 0V50M0 10H50M0 20H50M0 30H50M0 40H50",
      }),
      svg("path", { class: "sch-grid-bold", d: "M0 0V50M0 0H50" }),
    );
    const sheet = svg("rect", { width: "100%", height: "100%", fill: `url(#${id})` });
    this.#world.append(this.#drawing, this.#overlay);
    this.#svg.append(svg("defs", {}, this.#pattern), sheet, this.#world);
    this.element = h(
      "div",
      {
        class: "sch-canvas",
        tabindex: 0,
        role: "application",
        "aria-label": "Drawing",
        "aria-describedby": hint,
      },
      this.#svg,
    );
  }

  get size(): { width: number; height: number } {
    const { clientWidth, clientHeight } = this.element;
    return { width: clientWidth || 600, height: clientHeight || 400 };
  }

  /** The place on the grid, not rounded, of a point in the window. */
  locate({ clientX, clientY }: { clientX: number; clientY: number }): GridPoint {
    const { x, y } = this.offset({ clientX, clientY });
    return this.viewport.toGrid(x, y);
  }

  offset({ clientX, clientY }: { clientX: number; clientY: number }): GridPoint {
    const { left, top } = this.element.getBoundingClientRect();
    return { x: clientX - left, y: clientY - top };
  }

  holds({ clientX, clientY }: { clientX: number; clientY: number }): boolean {
    const { left, top, right, bottom } = this.element.getBoundingClientRect();
    return clientX >= left && clientX <= right && clientY >= top && clientY <= bottom;
  }

  /** Shows the whole drawing. */
  fit(circuit: Circuit): void {
    const { width, height } = this.size;
    const { document } = circuit;
    const isEmpty = document.components.length + document.wires.length === 0;
    this.viewport.fit(isEmpty ? null : withWords(circuit), width, height);
    this.refreshView();
  }

  refreshView(): void {
    const { x, y, scale } = this.viewport.transform;
    const place = `translate(${x} ${y}) scale(${scale / UNIT})`;
    this.#world.setAttribute("transform", place);
    this.#pattern.setAttribute("patternTransform", place);
    this.#svg.classList.toggle("far", scale < 9);
  }

  draw(
    circuit: Circuit,
    problems: SchematicProblem[],
    selection: ReadonlySet<string>,
    operating: OperatingValue[],
  ): void {
    const { document } = circuit;
    const values = new Map(operating.map((one) => [one.name.toLowerCase(), one]));
    const show = (signal: string) => {
      const known = values.get(signal);
      return known ? engineering(known.value, known.unit, 3) : "";
    };
    const wires = document.wires.map((wire) => {
      const line = drawWire(wire);
      line.classList.toggle("selected", selection.has(wire.id));
      return line;
    });
    const junctions = findJunctions(document).map(({ x, y }) =>
      svg("circle", { class: "sch-junction", cx: x * UNIT, cy: y * UNIT, r: 2.4 }),
    );
    const components = document.components.map((component) => {
      const signal = signalOf(circuit, component.id);
      const extra = show(signal || `i(${elementName(component).toLowerCase()})`);
      const group = drawComponent(component, { signal, extra });
      group.classList.add("sch-part");
      group.classList.toggle("selected", selection.has(component.id));
      return group;
    });
    const chosen = document.components
      .filter(({ id }) => selection.has(id))
      .map((component) => drawFrame(component, "sch-selection"));
    const byId = new Map(document.components.map((component) => [component.id, component]));
    const marks = problems.flatMap((problem) => {
      const component = byId.get(problem.component ?? "");
      return component ? [drawProblem(component, problem)] : [];
    });
    const readings = values.size > 0 ? nodeReadings(circuit, show) : [];
    const layers = [chosen, wires, junctions, components, marks, readings];
    this.#drawing.replaceChildren(...layers.map((layer) => svg("g", {}, ...layer)));
  }

  drawOverlay({ ghost, wire = [], box, cursor }: Overlay): void {
    const parts: SVGElement[] = wire.map(drawWire);
    if (ghost) {
      parts.push(...ghost.wires.map(drawWire));
      parts.push(...ghost.components.map((component) => drawComponent(component)));
    }
    if (box) {
      const { left, top, right, bottom } = box;
      const size = { width: (right - left) * UNIT, height: (bottom - top) * UNIT };
      parts.push(svg("rect", { class: "sch-box", x: left * UNIT, y: top * UNIT, ...size }));
    }
    if (cursor) {
      const [x, y] = [cursor.x * UNIT, cursor.y * UNIT];
      parts.push(svg("circle", { class: "sch-cursor", cx: x, cy: y, r: 4 }));
      parts.push(svg("path", { class: "sch-cursor", d: `M${x - 9} ${y}h18M${x} ${y - 9}v18` }));
    }
    this.#overlay.setAttribute("class", "sch-overlay");
    this.#overlay.replaceChildren(...parts);
  }
}

function signalOf(circuit: Circuit, id: string): string {
  const component = circuit.document.components.find((one) => one.id === id);
  if (!component?.kind.endsWith("probe")) return "";
  const alone = { ...circuit, document: { ...circuit.document, components: [component] } };
  return probedSignals(alone)[0] ?? "";
}

/** The drawing with the words beside its parts, which their own boxes leave out. */
function withWords(circuit: Circuit): Box {
  const { document } = circuit;
  const words = document.components.flatMap((component) =>
    wordsAround(component, signalOf(circuit, component.id)).map(({ text, x, y, anchor }) => {
      const width = text.length * LETTER_WIDTH;
      const left = x - { start: 0, middle: width / 2, end: width }[anchor];
      return { left, right: left + width, top: y - 0.7, bottom: y + 0.7 };
    }),
  );
  return joinBoxes([boxOf(document), ...words]);
}

/** The voltage of each net, on its longest wire. */
function nodeReadings({ nets, names }: Circuit, show: (signal: string) => string): SVGGElement[] {
  return nets.slice(0, NODE_READINGS).flatMap((net) => {
    const name = names.get(net) ?? "";
    // A probe shows the voltage itself.
    const isProbed = net.pins.some(({ component }) => component.kind === "voltage-probe");
    const text = name === "0" || isProbed ? "" : show(`v(${name})`);
    const length = ({ from, to }: Piece) =>
      Math.abs(from.x - to.x) + Math.abs(from.y - to.y) + (from.y === to.y ? 0.5 : 0);
    const [longest] = [...net.wires].sort((a, b) => length(b) - length(a));
    const at = longest ? middleOf(longest) : net.pins[0]?.at;
    return text === "" || !at ? [] : [drawReading(text, at.x, at.y)];
  });
}

function middleOf({ from, to }: Piece): GridPoint {
  return { x: (from.x + to.x) / 2, y: (from.y + to.y) / 2 };
}
