/** The words beside a symbol: which, and where they do not cover anything. */

import type { SchematicComponent } from "../../contracts";
import { definitionOf } from "../model/catalogue";
import { bodyOf } from "../model/geometry";
import { cleaned, valueOf } from "../model/values";

const PREFIXES: Record<string, string> = { meg: "M", u: "µ", mil: " mil", "": "" };
const PLAIN = /^([+-]?[\d.]+(?:e[+-]?\d+)?)(meg|[tgkmunpfa]?)$/i;

/** `4.7k` and `Ω` as `4.7 kΩ`; anything else as it was typed. */
export function pretty(text: string, unit: string): string {
  const [, digits, suffix = ""] = PLAIN.exec(cleaned(text)) ?? [];
  if (digits === undefined) return text;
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
      return shorten(read("value"));
    case "potentiometer":
      return `${read("value")}, ${read("position")}`;
    case "transformer":
      return `${read("primary")} : ${read("secondary")}`;
    case "zener":
      return read("bv");
    case "voltage-source":
    case "current-source":
      return shorten(sourceSummary(read));
    default:
      return "";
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
      return read("custom");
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
}

/** From one line of words to the next, in grid steps. */
export const LINE = 1.35;

/** The words of a part. `extra` is a measured value, if there is one. */
export function wordsOf(component: SchematicComponent, extra = ""): Words[] {
  const lines = [component.name, summaryOf(component), extra].filter((line) => line !== "");
  const { left, right, top, bottom } = bodyOf(component);
  const [middleX, middleY] = [(left + right) / 2, (top + bottom) / 2];
  const place = (x: number, y: number, anchor: Anchor) => (text: string, index: number) => ({
    text,
    x,
    y: y + index * LINE,
    anchor,
    strong: index === 0,
  });
  const beside = (side: "left" | "right") => {
    // A measured value goes below and does not push the others up.
    const own = lines.length - (extra === "" ? 0 : 1);
    const start = middleY - ((own - 1) * LINE) / 2;
    return lines.map(
      side === "left" ? place(left - 0.4, start, "end") : place(right + 0.4, start, "start"),
    );
  };
  const { kind, rotation, mirrored } = component;
  const upright = rotation === 90 || rotation === 270;
  switch (kind) {
    case "opamp": {
      const [name = "", ...rest] = lines;
      const middle = place(middleX, middleY, "middle")(name, 0);
      return [middle, ...rest.map(place(middleX, bottom + 0.7, "middle"))];
    }
    case "npn":
    case "pnp":
    case "nmos":
    case "pmos":
    case "njf":
    case "pjf":
      return upright ? beside("right") : beside(mirrored === (rotation === 0) ? "left" : "right");
    case "potentiometer":
      if (upright) return beside((rotation === 90) !== mirrored ? "left" : "right");
      return rotation === 0
        ? lines.map(place(middleX, bottom + 0.7, "middle"))
        : lines.map(place(middleX, top - 0.6 - (lines.length - 1) * LINE, "middle"));
    default:
      break;
  }
  if (upright && definitionOf(kind).pins.length === 2) return beside("right");
  const [name = "", ...rest] = lines;
  return [
    place(middleX, top - 0.6, "middle")(name, 0),
    ...rest
      .map(place(middleX, bottom + 0.7, "middle"))
      .map((words) => ({ ...words, strong: false })),
  ];
}
