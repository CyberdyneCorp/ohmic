/** Draws components and wires as SVG, in units of a tenth of a grid step. */

import type { GridPoint, SchematicComponent, SchematicProblem, SchematicWire } from "../../contracts";
import { svg } from "../../dom";
import { type Box, bodyOf, pinsOf } from "../model/geometry";
import { isBox } from "../model/block";
import { drawBlock } from "./block";
import { directionOf, flagWidth, LINE, placesForWords, type Words } from "./labels";
import { probeWords } from "./probes";
import { symbolOf, UNIT } from "./symbols";

function placement({ at, rotation, mirrored }: SchematicComponent): string {
  const mirror = mirrored ? " scale(-1 1)" : "";
  return `translate(${at.x * UNIT} ${at.y * UNIT}) rotate(${rotation})${mirror}`;
}

export function drawSymbol(component: SchematicComponent): SVGGElement {
  if (isBox(component.kind)) return drawBlock(component);
  const { lines, filled, body } = symbolOf(component.kind);
  const group = svg("g", { transform: placement(component) });
  if (body) group.append(svg("path", { class: "sch-body", d: body }));
  group.append(svg("path", { class: "sch-lines", d: lines }));
  if (filled) group.append(svg("path", { class: "sch-filled", d: filled }));
  return group;
}

const drawWords = ({ text, x, y, anchor, strong, signal = "" }: Words): SVGTextElement =>
  svg(
    "text",
    {
      class: strong ? "sch-name" : "sch-value",
      x: x * UNIT,
      y: y * UNIT,
      "text-anchor": anchor,
      "dominant-baseline": "central",
      "data-signal": signal !== "" && signal,
    },
    text,
  );

/** A flag with the name of a net, always upright. */
function drawFlag(component: SchematicComponent): SVGGElement {
  const { at, name } = component;
  const width = flagWidth(name);
  const group = svg("g", { transform: `translate(${at.x * UNIT} ${at.y * UNIT})` });
  const add = (outline: string, x: number, y: number) =>
    group.append(
      svg("path", { class: "sch-flag", d: outline }),
      svg(
        "text",
        {
          class: "sch-flag-text",
          x,
          y: y + 0.5,
          "text-anchor": "middle",
          "dominant-baseline": "central",
        },
        name,
      ),
    );
  const half = width / 2;
  switch (directionOf(component)) {
    case "right":
      add(`M0 0L6 -8H${6 + width}V8H6Z`, 6 + half, 0);
      break;
    case "left":
      add(`M0 0L-6 -8H${-6 - width}V8H-6Z`, -6 - half, 0);
      break;
    case "up":
      add(`M0 0L-5 -6H${-half}V-22H${half}V-6H5Z`, 0, -14);
      break;
    case "down":
      add(`M0 0L-5 6H${-half}V22H${half}V6H5Z`, 0, 14);
      break;
  }
  return group;
}

/** The signal, and below it the value if it is known. */
function drawProbe(component: SchematicComponent, signal: string, value: string): SVGGElement {
  const words = probeWords(component, signal);
  const lines =
    value === ""
      ? [words]
      : [
          { ...words, y: words.y - LINE },
          { ...words, text: value, signal },
        ];
  return svg("g", { class: component.kind }, drawSymbol(component), ...lines.map(drawWords));
}

interface Lettering {
  /** What a probe measures, and the value if it is known. */
  signal?: string;
  value?: string;
  /** The words of a part, where there is room for them. */
  words?: Words[] | undefined;
}

export function drawComponent(
  component: SchematicComponent,
  { signal = "", value = "", words }: Lettering = {},
): SVGGElement {
  const { kind } = component;
  if (kind === "label") return drawFlag(component);
  if (kind === "ground") return drawSymbol(component);
  if (kind === "voltage-probe" || kind === "current-probe") {
    return drawProbe(component, signal, value);
  }
  const usual = () => placesForWords(component)[0] ?? [];
  return svg("g", {}, drawSymbol(component), ...(words ?? usual()).map(drawWords));
}

export const drawWire = ({ from, to }: Pick<SchematicWire, "from" | "to">, isBus = false): SVGLineElement =>
  svg("line", {
    class: isBus ? "sch-wire bus" : "sch-wire",
    x1: from.x * UNIT,
    y1: from.y * UNIT,
    x2: to.x * UNIT,
    y2: to.y * UNIT,
  });

/** The frame around a part that is selected or has a problem. */
export function drawFrame(component: SchematicComponent, name: string, title = ""): SVGRectElement {
  const { left, top, right, bottom } = bodyOf(component);
  const gap = 0.35;
  const frame = svg("rect", {
    class: name,
    x: (left - gap) * UNIT,
    y: (top - gap) * UNIT,
    width: (right - left + 2 * gap) * UNIT,
    height: (bottom - top + 2 * gap) * UNIT,
    rx: 2,
  });
  if (title !== "") frame.append(svg("title", {}, title));
  return frame;
}

/** Marks a problem at the pin or part that it concerns. */
export function drawProblem(
  component: SchematicComponent,
  { severity, message, pin }: SchematicProblem,
): SVGElement {
  const place = pin === undefined ? undefined : pinsOf(component).find((one) => one.pin === pin);
  if (!place) return drawFrame(component, `sch-problem ${severity}`, message);
  const mark = {
    class: `sch-open ${severity}`,
    cx: place.at.x * UNIT,
    cy: place.at.y * UNIT,
    r: 3.5,
  };
  return svg("circle", mark, svg("title", {}, message));
}

const readingWidth = (text: string): number => text.length * 9.5 * 0.62 + 6;

export function readingBox(text: string, { x, y }: GridPoint): Box {
  const half = readingWidth(text) / 2 / UNIT;
  return { left: x - half, right: x + half, top: y - 0.65, bottom: y + 0.65 };
}

/** A small plate with a voltage, over a place in the drawing. */
export function drawReading(text: string, signal: string, { x, y }: GridPoint): SVGGElement {
  const width = readingWidth(text);
  return svg(
    "g",
    { class: "sch-reading", transform: `translate(${x * UNIT} ${y * UNIT})` },
    svg("rect", { x: -width / 2, y: -6.5, width, height: 13, rx: 2 }),
    svg(
      "text",
      { ...{ "text-anchor": "middle", "dominant-baseline": "central" }, y: 0.5, "data-signal": signal },
      text,
    ),
  );
}

/** Changes a value in its place, which is much quicker than to draw everything again. */
export function writeValue(element: Element, text: string): void {
  if (element.textContent === text) return;
  element.textContent = text;
  const plate = element.previousElementSibling;
  if (plate?.tagName !== "rect") return;
  const width = readingWidth(text);
  plate.setAttribute("x", String(-width / 2));
  plate.setAttribute("width", String(width));
}
