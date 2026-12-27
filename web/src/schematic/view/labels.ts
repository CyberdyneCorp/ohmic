/** The words beside a symbol: which, and where they do not cover anything. */

import type { GridPoint, SchematicComponent } from "../../contracts";
import { isSmall, shapeOf, sidesOfPart, summaryOfBlock } from "../model/block";
import { definitionOf } from "../model/catalogue";
import { type Box, bodyOf, overlap } from "../model/geometry";
import { engineering } from "../../units";
import { cleaned, parseNumber, valueOf } from "../model/values";
import { widthOfText } from "./lettering";
import { UNIT } from "./symbols";

const PREFIXES: Record<string, string> = { meg: "M", u: "µ", mil: " mil", "": "" };
const PLAIN = /^([+-]?[\d.]+(?:e[+-]?\d+)?)(meg|[tgkmunpfa]?)$/i;

/** Numbers with more letters than this were computed, and not chosen. */
const MOST_DIGITS = 7;

/** `3.69030941553353e-11` and `H` as `36.9 pH`. */
function rounded(text: string, unit: string): string {
  const value = parseNumber(text);
  if (value === null) return text;
  return engineering(value, unit).replace(/(\.\d*?)0+( |$)/, "$1$2").replace(/\.( |$)/, "$1");
}

/** `4.7k` and `Ω` as `4.7 kΩ`; anything else as it was typed. */
export function pretty(text: string, unit: string): string {
  const [, digits, suffix = ""] = PLAIN.exec(cleaned(text)) ?? [];
  if (digits === undefined) return text;
  if (digits.length > MOST_DIGITS || /e/i.test(digits)) return rounded(text, unit);
  const lower = suffix.toLowerCase();
  const prefix = PREFIXES[lower] ?? (lower === "t" || lower === "g" ? lower.toUpperCase() : lower);
  return `${digits} ${prefix}${unit}`.trim();
}

const shorten = (text: string): string => (text.length > 18 ? `${text.slice(0, 17)}…` : text);

/** What one wants to know about a part at a glance. */
export function summaryOf(component: SchematicComponent): string {
  const { parameters } = definitionOf(component.kind);
  const read = (key: string) => {
    const parameter = parameters.find((one) => one.key === key);
    return parameter ? pretty(valueOf(component, parameter), parameter.unit) : "";
  };
  switch (component.kind) {
    case "resistor":
    case "capacitor":
    case "inductor":
      return shorten(read("value") || read("more"));
    case "potentiometer":
      return `${read("value")}, ${read("position")}`;
    case "transformer":
      return `${read("primary")} : ${read("secondary")}`;
    case "zener":
      return shorten(read("model") || read("bv"));
    case "block":
      return shorten(summaryOfBlock(component));
    case "voltage-source":
    case "current-source":
      return shorten(sourceSummary(read));
    case "module":
      return shorten(read("module"));
    default:
      return shorten(read("model"));
  }
}

function sourceSummary(read: (key: string) => string): string {
  switch (read("wave")) {
    case "sine":
      return `${read("amplitude")}, ${read("frequency")}`;
    case "pulse":
      return `${read("low").replace(/ \D*$/, "")} / ${read("high")} pulse`;
    case "pwl":
      return "PWL";
    case "custom":
      // The waveform tells more than the values for other analyses before it.
      return read("custom").replace(/^dc\s+\S+\s+(?=[a-z]+\s*\()/i, "");
    default:
      return read("value");
  }
}

export type Anchor = "start" | "middle" | "end";

export interface Words {
  text: string;
  /** In grid steps; the middle of the line. */
  x: number;
  y: number;
  anchor: Anchor;
  /** The name is stronger than the rest. */
  strong: boolean;
  /** What the text measures, if it is a value from the simulator. */
  signal?: string;
}

/** From one line of words to the next, in grid steps. */
export const LINE = 1.35;

const HALF_HEIGHT = 0.55;

/** The room that a line of words takes. */
export function boxOfWords({ text, x, y, anchor, strong }: Words): Box {
  const width = widthOfText(text, strong);
  const left = x - { start: 0, middle: width / 2, end: width }[anchor];
  return { left, right: left + width, top: y - HALF_HEIGHT, bottom: y + HALF_HEIGHT };
}

/** The room of the words of a part at their usual place. */
export const wordBoxes = (component: SchematicComponent): Box[] =>
  hasWords(component) ? (placesForWords(component)[0] ?? []).map(boxOfWords) : [];

export const hasWords = ({ kind }: SchematicComponent): boolean =>
  kind !== "ground" && kind !== "label" && !kind.endsWith("probe");

type Side = "left" | "right" | "above" | "below" | "around" | "inside" | "corner";

/** Every place for the name and value of a part, the usual one first. */
export function placesForWords(component: SchematicComponent): Words[][] {
  const lines = [component.name, summaryOf(component)].filter((line) => line !== "");
  const usual = usualSide(component);
  const others: Side[] = ["right", "left", "around", "above", "below", "corner"];
  const places = [usual, ...others.filter((side) => side !== usual)].map((side) =>
    wordsAt(component, lines, side),
  );
  // Where all of these are taken, a little higher or lower may be free.
  const body = bodyOf(component);
  const shifted = SHIFTS.flatMap((by) =>
    places.map((words) => words.map((line) => ({ ...line, y: line.y + by }))),
  ).filter((words) => words.every((line) => overlap(boxOfWords(line), body) < TOUCH));
  return [...places, ...shifted];
}

/** Words may cover this much of their own symbol. */
const TOUCH = 0.05;

const SHIFTS = [-0.7, 0.7, -1.4, 1.4];

function usualSide(component: SchematicComponent): Side {
  const { kind, rotation, mirrored } = component;
  const upright = rotation === 90 || rotation === 270;
  switch (kind) {
    case "opamp":
      return "inside";
    case "npn":
    case "pnp":
    case "nmos":
    case "pmos":
    case "nmos-body":
    case "pmos-body":
    case "njf":
    case "pjf":
      return !upright && mirrored === (rotation === 0) ? "left" : "right";
    case "potentiometer":
      if (upright) return (rotation === 90) !== mirrored ? "left" : "right";
      return rotation === 0 ? "below" : "above";
    case "block":
    case "module":
      if (!isSmall(component)) return besidePins(component);
      return upright ? "right" : "around";
    default:
      return upright && shapeOf(component).pins.length === 2 ? "right" : "around";
  }
}

/** The side of a block without pins, or beside those at its top. */
function besidePins(component: SchematicComponent): Side {
  const [, , top, bottom] = sidesOfPart(component);
  if (top.length === 0) return bottom.length === 0 ? "around" : "above";
  return bottom.length === 0 ? "below" : "corner";
}

function wordsAt(component: SchematicComponent, lines: string[], side: Side): Words[] {
  const { left, right, top, bottom } = bodyOf(component);
  const [middleX, middleY] = [(left + right) / 2, (top + bottom) / 2];
  const last = lines.length - 1;
  const from = (x: number, y: number, anchor: Anchor) =>
    lines.map((text, index) => ({ text, x, y: y + index * LINE, anchor, strong: index === 0 }));
  /** The name at one height, the others below the part. */
  const apart = (y: number) => {
    const below = from(middleX, bottom + 0.7 - LINE, "middle");
    return below.map((words, index) => (index === 0 ? { ...words, y } : words));
  };
  switch (side) {
    case "left":
      return from(left - 0.4, middleY - (last * LINE) / 2, "end");
    case "right":
      return from(right + 0.4, middleY - (last * LINE) / 2, "start");
    case "above":
      return from(middleX, top - 0.6 - last * LINE, "middle");
    case "below":
      return from(middleX, bottom + 0.7, "middle");
    case "around":
      return apart(top - 0.6);
    case "corner":
      return from(right - 0.6, top - 0.6 - last * LINE, "start");
    case "inside":
      return apart(middleY);
  }
}

/** Every place for a measured value, near the words that a part has already. */
export function placesForValue(component: SchematicComponent, own: Words[], text: string): Words[] {
  const { left, right, top, bottom } = bodyOf(component);
  const [middleX, middleY] = [(left + right) / 2, (top + bottom) / 2];
  const at = (x: number, y: number, anchor: Anchor): Words => ({ text, x, y, anchor, strong: false });
  const [first, last] = [own[0], own.at(-1)];
  const below = last ? [at(last.x, last.y + LINE, last.anchor)] : [];
  const above = first ? [at(first.x, first.y - LINE, first.anchor)] : [];
  const beside = [0, ...SHIFTS].flatMap((by) => [
    at(left - 0.4, middleY + by, "end"),
    at(right + 0.4, middleY + by, "start"),
  ]);
  const over = [0.7, 2].flatMap((by) => [
    at(middleX, bottom + by, "middle"),
    at(middleX, top - by, "middle"),
  ]);
  return [...below, ...beside.slice(0, 2), ...above, ...beside.slice(2), ...over];
}

/** The width of a letter compared with its height, near enough to draw around text. */
const LETTER = 0.58;
const FLAG_TEXT = 11;

type Direction = "right" | "left" | "up" | "down";

/** The four ways in which a flag can point, after turning and mirroring. */
export function directionOf({
  rotation,
  mirrored,
}: Pick<SchematicComponent, "rotation" | "mirrored">): Direction {
  if (rotation === 90) return "down";
  if (rotation === 270) return "up";
  return (rotation === 180) !== mirrored ? "left" : "right";
}

/** In units of the drawing. */
export const flagWidth = (name: string): number =>
  Math.max(name.length, 1) * FLAG_TEXT * LETTER + 8;

/** The room that a flag takes, in grid steps. */
export function labelBox(name: string, at: GridPoint, direction: Direction): Box {
  const width = flagWidth(name);
  const [left, top, right, bottom] = {
    right: [0, -8, 6 + width, 8],
    left: [-6 - width, -8, 0, 8],
    up: [-width / 2, -22, width / 2, 0],
    down: [-width / 2, 0, width / 2, 22],
  }[direction] as [number, number, number, number];
  return {
    ...{ left: at.x + left / UNIT, right: at.x + right / UNIT },
    ...{ top: at.y + top / UNIT, bottom: at.y + bottom / UNIT },
  };
}

export const flagBox = (component: SchematicComponent): Box =>
  labelBox(component.name, component.at, directionOf(component));
