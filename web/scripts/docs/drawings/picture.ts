/** Pictures of circuits for the text, with the symbols of the schematic editor. */

import type { Block, Drawing } from "../../../src/docs/drawings/drawing.ts";
import { svg } from "../../../src/dom.ts";
import { findJunctions } from "../../../src/schematic/model/connectivity.ts";
import { type Box, bodyOf, joinBoxes, pinsOf } from "../../../src/schematic/model/geometry.ts";
import { readCircuit } from "../../../src/schematic/model/netlist.ts";
import { arrange, longVoltage } from "../../../src/schematic/view/arrange.ts";
import { boxOfWords, flagBox, type Words } from "../../../src/schematic/view/labels.ts";
import { drawComponent, drawWire, readingBox } from "../../../src/schematic/view/parts.ts";
import { UNIT } from "../../../src/schematic/view/symbols.ts";

/** Pixels for one unit of the drawing, where there is room. */
const SCALE = 1.5;
const MARGIN = 0.6;

/** The editor has these in its style sheet, but a file must do without. */
const LOOKS: Record<string, Record<string, string>> = {
  "sch-lines": { fill: "none", stroke: "currentColor", "stroke-width": "1.6", "stroke-linejoin": "round" },
  "sch-filled": { fill: "currentColor" },
  "sch-wire": { stroke: "currentColor", "stroke-width": "1.6", "stroke-linecap": "round" },
  "sch-junction": { fill: "currentColor" },
  "sch-flag": { fill: "none", stroke: "currentColor", "stroke-width": "1.2" },
  "sch-name": { "font-weight": "700" },
};

function dress(picture: SVGElement): void {
  for (const element of picture.querySelectorAll("[class]")) {
    const looks = LOOKS[element.getAttribute("class") ?? ""] ?? {};
    for (const [name, value] of Object.entries(looks)) element.setAttribute(name, value);
  }
  for (const body of picture.querySelectorAll(".sch-body")) body.remove();
}

function drawBlock({ name, text, box, pins }: Block): SVGElement {
  const { left, top, right, bottom } = box;
  const size = { width: (right - left) * UNIT, height: (bottom - top) * UNIT };
  const middle = { x: ((left + right) / 2) * UNIT, "text-anchor": "middle", "dominant-baseline": "central" };
  const y = ((top + bottom) / 2) * UNIT;
  const labels = pins.map(([x, y, label = ""]) => {
    const [at, anchor] = x === left ? [x + 0.4, "start"] : [x - 0.4, "end"];
    const place = { x: at * UNIT, y: y * UNIT, "text-anchor": anchor, "dominant-baseline": "central" };
    return svg("text", { class: "sch-value", ...place }, label);
  });
  return svg(
    "g",
    {},
    svg("rect", { class: "sch-lines", x: left * UNIT, y: top * UNIT, ...size }),
    svg("text", { class: "sch-name", ...middle, y: y - 7 }, name),
    svg("text", { class: "sch-value", ...middle, y: y + 7 }, text),
    ...labels,
  );
}

/** Where the page writes the voltages, for which the picture keeps room. */
function voltageBoxes({ document, blocks }: Drawing): Box[] {
  const { readings } = arrange(readCircuit(document), new Map(), longVoltage, blocks.map(({ box }) => box));
  return readings.map(({ text, ...at }) => readingBox(text, at));
}

function boxOf(drawing: Drawing, words: Words[]): Box {
  const { document, blocks } = drawing;
  const parts = document.components.map((part) => (part.kind === "label" ? flagBox(part) : bodyOf(part)));
  const pins = document.components.flatMap(pinsOf).map(({ at }) => at);
  const ends = [...document.wires.flatMap(({ from, to }) => [from, to]), ...pins];
  const points = ends.map(({ x, y }) => ({ left: x, right: x, top: y, bottom: y }));
  return joinBoxes([...parts, ...points, ...blocks.map(({ box }) => box), ...voltageBoxes(drawing), ...words.map(boxOfWords)]);
}

/** The words of each part, by its id. */
function wordsOf({ document, captions, blocks }: Drawing): Map<string, Words[]> {
  // Waveforms are long. Only what is shown needs room.
  const components = document.components.map((part) =>
    part.kind.endsWith("source") && captions[part.name]
      ? { ...part, values: { wave: "custom", custom: captions[part.name] ?? "" } }
      : part,
  );
  const taken = blocks.map(({ box }) => box);
  const { words } = arrange(readCircuit({ ...document, components }), new Map(), () => "", taken);
  for (const { id, name } of document.components) {
    const [title, value] = words.get(id) ?? [];
    const text = captions[name];
    if (title && value && text !== undefined) words.set(id, [title, { ...value, text }]);
  }
  return words;
}

/** The text of the SVG file. */
export function picture(drawing: Drawing): string {
  const { document, blocks } = drawing;
  const words = wordsOf(drawing);
  const { left, top, right, bottom } = boxOf(drawing, [...words.values()].flat());
  const [width, height] = [right - left, bottom - top].map((size) => Math.ceil((size + 2 * MARGIN) * UNIT));
  const junctions = findJunctions(document).map(({ x, y }) =>
    svg("circle", { class: "sch-junction", cx: x * UNIT, cy: y * UNIT, r: 2.4 }),
  );
  const image = svg(
    "svg",
    {
      xmlns: "http://www.w3.org/2000/svg",
      viewBox: `${Math.floor((left - MARGIN) * UNIT)} ${Math.floor((top - MARGIN) * UNIT)} ${width} ${height}`,
      width: (width ?? 0) * SCALE,
      height: (height ?? 0) * SCALE,
      // GitHub shows the file alone, on white or on black.
      color: "#64798a",
      fill: "currentColor",
      "font-family": "sans-serif",
      "font-size": 11,
    },
    ...document.wires.map((wire) => drawWire(wire)),
    ...junctions,
    ...document.components.map((part) => {
      const drawn = drawComponent(part, { words: words.get(part.id) });
      // The page writes another value when somebody changes it.
      drawn.querySelector(".sch-value")?.setAttribute("data-part", part.name);
      return drawn;
    }),
    ...blocks.map(drawBlock),
  );
  dress(image);
  return `${image.outerHTML.replace(/><\/(line|path|circle|rect)>/g, "/>").replace(/></g, ">\n<")}\n`;
}
