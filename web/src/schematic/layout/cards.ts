/** Recognises the models and the op-amp that the editor writes itself. */

import type { ComponentKind } from "../../contracts";
import { definitionOf, isKind } from "../model/catalogue";
import { CARDS, ledVoltage, OPAMP } from "../model/models";

export interface OwnCard {
  kind: ComponentKind;
  values: Record<string, string>;
}

/** The kind whose name the editor gives to a model, such as `npn` for `npn_2`. */
function kindOfName(name: string): ComponentKind | null {
  const [, kind] = /^(.+)_\d+$/.exec(name) ?? [];
  return isKind(kind) && CARDS[kind] ? kind : null;
}

/** The values of a card, if the editor would write exactly this line for them. */
export function readCard(line: string): (OwnCard & { name: string }) | null {
  const [, name = "", card = ""] = /^\.model (\S+) (.+)$/.exec(line) ?? [];
  const kind = kindOfName(name);
  const write = kind && CARDS[kind];
  if (!kind || !write) return null;
  const given = Object.fromEntries(
    [...card.matchAll(/(\w+)=([^\s)]+)/g)].map(([, key = "", value = ""]) => [key, value]),
  );
  const known = new Set(definitionOf(kind).parameters.map(({ key }) => key));
  const candidates = kind === "led" ? ledValues(given) : [{ ...given, cgo: given["cgso"] ?? "" }];
  for (const candidate of candidates) {
    const values = Object.fromEntries(Object.entries(candidate).filter(([key]) => known.has(key)));
    if (write((key) => values[key] ?? "") === card) return { name, kind, values };
  }
  return null;
}

/**
 * The card of an LED has its saturation current, which many pairs of a voltage
 * and a current give. The pair at 20 mA stands for them.
 */
function ledValues(given: Record<string, string>): Record<string, string>[] {
  const current = "20m";
  const voltage = ledVoltage(Number(given["is"]), 0.02, Number(given["rs"]));
  if (!Number.isFinite(voltage)) return [];
  return [2, 3, 4, 5, 6, 7, 8].map((digits) => ({
    ...given,
    vf: String(Number(voltage.toPrecision(digits))),
    if: current,
  }));
}

const OPAMP_LINES = OPAMP.split("\n");

/** Where the subcircuit of the op-amp stands among the lines, or -1. */
export function findOpamp(lines: string[]): number {
  return lines.findIndex((_, start) =>
    OPAMP_LINES.every((line, index) => lines[start + index] === line),
  );
}

export const withoutOpamp = (lines: string[], start: number): string[] => [
  ...lines.slice(0, start),
  ...lines.slice(start + OPAMP_LINES.length),
];

const OPAMP_KEYS = definitionOf("opamp").parameters.map(({ key }) => key);

/** The values of an op-amp from the text after its nodes. */
export function opampValues(text: string): Record<string, string> | null {
  const pattern = new RegExp(`^opamp ${OPAMP_KEYS.map((key) => `${key}=(\\S+)`).join(" ")}$`);
  const found = pattern.exec(text);
  if (!found) return null;
  return Object.fromEntries(OPAMP_KEYS.map((key, index) => [key, found[index + 1] ?? ""]));
}
