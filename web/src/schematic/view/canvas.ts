/** The sheet: shows a drawing with its marks, and turns pixels into grid steps. */

import { lowerName } from "../model/case";
import type { GridPoint, OperatingValue, SchematicProblem } from "../../contracts";
import { h, svg } from "../../dom";
import { engineering } from "../../units";
import { findJunctions, isBus } from "../model/connectivity";
import { boxOf, type Fragment } from "../model/edit";
import { type Box, joinBoxes } from "../model/geometry";
import { type Circuit, probedSignals } from "../model/netlist";
import type { Piece } from "../model/wires";
import { type Arrangement, arrange, type Show } from "./arrange";
import { boxOfWords, flagBox } from "./labels";
import {
  drawComponent,
  drawFrame,
  drawProblem,
  drawReading,
  drawWire,
  readingBox,
  writeValue,
} from "./parts";
import { probeWords } from "./probes";
import { UNIT } from "./symbols";
import { Viewport } from "./viewport";

/** What lies over the drawing while somebody works on it. */
export interface Overlay {
  ghost?: Fragment | null;
  wire?: Piece[];
  box?: Box | null;
  cursor?: GridPoint | null;
}

let patterns = 0;

export class Canvas {
  readonly element: HTMLElement;
  readonly viewport = new Viewport();
  readonly #svg = svg("svg", { "aria-hidden": "true", focusable: "false" });
  readonly #pattern: SVGPatternElement;
  /** A second drawing in front, so that moving charges can go between the two. */
  readonly #front = svg("svg", { class: "sch-front", "aria-hidden": "true", focusable: "false" });
  readonly #world = svg("g");
  readonly #frontWorld = svg("g");
  readonly #drawing = svg("g");
  readonly #plates = svg("g");
  readonly #overlay = svg("g");
  /** Called when the drawing has another place or size on the sheet. */
  onView: () => void = () => {};
  #arrangement: { circuit: Circuit; operating: OperatingValue[]; found: Arrangement } | null = null;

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
    this.#world.append(this.#drawing);
    this.#frontWorld.append(this.#plates, this.#overlay);
    this.#front.append(this.#frontWorld);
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
      this.#front,
    );
  }

  /** Puts something between the drawing and what stands in front of it. */
  insert(element: HTMLElement): void {
    this.#front.before(element);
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
    this.#frontWorld.setAttribute("transform", place);
    this.#pattern.setAttribute("patternTransform", place);
    this.#svg.classList.toggle("far", scale < 9);
    this.onView();
  }

  draw(
    circuit: Circuit,
    problems: SchematicProblem[],
    selection: ReadonlySet<string>,
    operating: OperatingValue[],
  ): void {
    const { document } = circuit;
    const values = new Map(operating.map((one) => [lowerName(one.name), one]));
    const show: Show = (signal) => {
      const known = values.get(signal);
      return known ? engineering(known.value, known.unit, 3) : "";
    };
    const buses = new Set(circuit.nets.filter(isBus).flatMap((net) => net.wires));
    const wires = document.wires.map((wire) => {
      const line = drawWire(wire, buses.has(wire));
      line.classList.toggle("selected", selection.has(wire.id));
      return line;
    });
    const junctions = findJunctions(document).map(({ x, y }) =>
      svg("circle", { class: "sch-junction", cx: x * UNIT, cy: y * UNIT, r: 2.4 }),
    );
    const signals = signalsOf(circuit);
    const { words, readings } = this.#arranged(circuit, signals, operating, show);
    const components = document.components.map((component) => {
      const { id } = component;
      const signal = signals.get(id) ?? "";
      const group = drawComponent(component, { signal, value: show(signal), words: words.get(id) });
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
    this.#plates.replaceChildren(...readings.map(({ text, signal, ...at }) => drawReading(text, signal, at)));
    const layers = [chosen, wires, junctions, components, marks];
    this.#drawing.replaceChildren(...layers.map((layer) => svg("g", {}, ...layer)));
  }

  /** Writes other values where values are, such as those of another time. */
  writeValues(valueOf: (signal: string) => OperatingValue | null): void {
    for (const element of this.element.querySelectorAll<SVGElement>("[data-signal]")) {
      const known = valueOf(element.dataset["signal"] ?? "");
      if (known) writeValue(element, engineering(known.value, known.unit, 3));
    }
  }

  /** Selecting or marking something does not move the words, so they are found once. */
  #arranged(
    circuit: Circuit,
    signals: ReadonlyMap<string, string>,
    operating: OperatingValue[],
    show: Show,
  ): Arrangement {
    const known = this.#arrangement;
    if (known?.circuit === circuit && known.operating === operating) return known.found;
    const found = arrange(circuit, signals, show);
    this.#arrangement = { circuit, operating, found };
    return found;
  }

  drawOverlay({ ghost, wire = [], box, cursor }: Overlay): void {
    const parts: SVGElement[] = wire.map((piece) => drawWire(piece));
    if (ghost) {
      parts.push(...ghost.wires.map((piece) => drawWire(piece)));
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

/** What each probe measures, by its id. */
function signalsOf(circuit: Circuit): Map<string, string> {
  const probes = circuit.document.components.filter(({ kind }) => kind.endsWith("probe"));
  return new Map(
    probes.map((probe) => {
      const alone = { ...circuit, document: { ...circuit.document, components: [probe] } };
      // The number of a bus is in the oscilloscope only.
      const [signal = "", ...others] = probedSignals(alone);
      return [probe.id, others.length > 0 ? "" : signal];
    }),
  );
}

/** As long as most readings, to keep room for those that come later. */
const placeholder: Show = (signal) => {
  if (signal.startsWith("v(")) return "12.0 V";
  // The simulator knows these currents.
  return /^i\([vl]/.test(signal) ? "-12.3 mA" : "";
};

/** The drawing with the words beside its parts, which their own boxes leave out. */
function withWords(circuit: Circuit): Box {
  const { document } = circuit;
  const signals = signalsOf(circuit);
  const { words, readings } = arrange(circuit, signals, placeholder);
  const others = document.components.flatMap((component) => {
    if (component.kind === "label") return [flagBox(component)];
    const signal = signals.get(component.id);
    return signal ? [boxOfWords(probeWords(component, signal))] : [];
  });
  const parts = [...words.values()].flat().map(boxOfWords);
  const plates = readings.map((one) => readingBox(one.text, one));
  return joinBoxes([boxOf(document), ...parts, ...plates, ...others]);
}
