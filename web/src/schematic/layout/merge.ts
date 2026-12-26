/**
 * The editor writes some parts as several elements: a potentiometer, coupled
 * inductors, a current probe. Here they become one part again.
 */

import { lowerName } from "../model/case";
import type { ElementText, SchematicComponent } from "../../contracts";
import { definitionOf } from "../model/catalogue";
import { addStatements, Statements } from "../model/elements";
import { parseNumber } from "../model/values";
import { GROUND, type Part, type Probe } from "./plan";
import { wordsOf } from "./words";

const same = (a: string, b: string): boolean => lowerName(a) === lowerName(b);

/** The lines that a part would become. */
function linesOf({ kind, name, values, nodes }: Part): string[] {
  const component: SchematicComponent = {
    ...{ id: "", kind, name, values },
    ...{ at: { x: 0, y: 0 }, rotation: 0, mirrored: false },
  };
  const statements = new Statements();
  addStatements(statements, component, (pin) => nodes[pin] ?? "");
  return statements.lines();
}

/** Puts `whole` in the place of the first of `pieces`. */
function replace(parts: Part[], pieces: Part[], whole: Part): Part[] {
  return parts.flatMap((part) => (part === pieces[0] ? [whole] : pieces.includes(part) ? [] : [part]));
}

const SUFFIXES: [string, number][] = [["meg", 1e6], ["k", 1e3], ["", 1], ["m", 1e-3]];

/** Such as `4.7k`. */
export function shortNumber(value: number): string {
  const rounded = Number(value.toPrecision(6));
  const [suffix, scale] = SUFFIXES.find(([, one]) => Math.abs(rounded) >= one) ?? ["", 1];
  return `${Number((rounded / scale).toPrecision(6))}${suffix}`;
}

/** The whole resistance and the share of the first part. */
function shareOf(a: string, b: string): { total: string; share: number } | null {
  const [, inner, first] = /^\{max\(\((.*)\)\*([\d.e-]+), 0\.001\)\}$/.exec(a) ?? [];
  if (inner !== undefined) return { total: `{${inner}}`, share: Number(first) };
  const [low, high] = [parseNumber(a), parseNumber(b)];
  if (low === null || high === null || low + high <= 0) return null;
  return { total: shortNumber(low + high), share: low / (low + high) };
}

export function mergePotentiometers(parts: Part[]): Part[] {
  return parts.reduce((merged, a, index) => {
    const b = parts[index + 1];
    const name = a.name.slice(0, -1);
    const isPair =
      a.kind === "resistor" &&
      b?.kind === "resistor" &&
      /^rv/i.test(name) &&
      a.name === `${name}a` &&
      b.name === `${name}b`;
    const found = isPair ? shareOf(a.values["value"] ?? "", b.values["value"] ?? "") : null;
    if (!b || !found) return merged;
    const nodes = { a: a.nodes["a"] ?? "", wiper: a.nodes["b"] ?? "", b: b.nodes["b"] ?? "" };
    const written = [...linesOf(a), ...linesOf(b)].join("\n");
    for (const digits of [0, 1, 2, 4, 6]) {
      const position = String(Number((100 * found.share).toFixed(digits)));
      const values = { value: found.total, position };
      const whole: Part = { kind: "potentiometer", name, values, nodes };
      if (linesOf(whole).join("\n") === written) return replace(merged, [a, b], whole);
    }
    return merged;
  }, parts);
}

const isPlainInductor = (part: Part | undefined): part is Part =>
  part?.kind === "inductor" &&
  (part.values["ic"] ?? "") === "" &&
  part.values["more"] === "" &&
  part.values["value"] !== "";

/**
 * `K1 L1 L2 0.9` and its two inductors. Two that share a node are the halves of
 * one coil with a tap, which looks better as two inductors.
 */
export function mergeTransformers(parts: Part[], elements: ElementText[]): Part[] {
  const couplings = elements.filter(({ name }) => /^k/i.test(name));
  const coupled = couplings.flatMap(({ pieces }) => wordsOf(pieces.join("")).slice(1, -1));
  return couplings.reduce((merged, { name, pieces }) => {
    const [, first = "", second = "", coupling = "", ...others] = wordsOf(pieces.join(""));
    const [a, b] = [first, second].map((one) => merged.find((part) => same(part.name, one)));
    const isOnlyHere = [first, second].every(
      (one) => coupled.filter((other) => same(one, other)).length === 1,
    );
    if (!isPlainInductor(a) || !isPlainInductor(b) || others.length > 0 || !isOnlyHere) return merged;
    const primary = Object.values(a.nodes);
    if (Object.values(b.nodes).some((node) => node !== GROUND && primary.includes(node))) return merged;
    if (!((parseNumber(coupling) ?? 0) > 0) && !/^\{[^{}]+\}$/.test(coupling)) return merged;
    const isUsual = a.name === `L${name}p` && b.name === `L${name}s`;
    const whole: Part = {
      kind: "transformer",
      name,
      values: {
        ...{ primary: a.values["value"] ?? "", secondary: b.values["value"] ?? "", coupling },
        ...{ first: isUsual ? "" : a.name, second: isUsual ? "" : b.name },
      },
      nodes: {
        ...{ p1: a.nodes["a"] ?? "", p2: a.nodes["b"] ?? "" },
        ...{ s1: b.nodes["a"] ?? "", s2: b.nodes["b"] ?? "" },
      },
    };
    const rest = merged.filter((part) => !(part.kind === "block" && part.name === name));
    return replace(rest, [a, b].sort((x, y) => rest.indexOf(x) - rest.indexOf(y)), whole);
  }, parts);
}

/** A source of 0 V that the editor puts beside a pin to measure the current into it. */
export interface Meter {
  source: Part;
  part: Part;
  pin: string;
}

export function findMeter(parts: Part[], name: string): Meter | null {
  const source = parts.find((part) => part.kind === "voltage-source" && same(part.name, name));
  const inner = source?.nodes["minus"];
  if (!source || inner === undefined || source.values["value"] !== "0") return null;
  const uses = parts.flatMap((part) =>
    Object.entries(part.nodes)
      .filter(([, node]) => node === inner)
      .map(([pin]) => ({ part, pin })),
  );
  const [other, ...more] = uses.filter(({ part }) => part !== source);
  if (!other || more.length > 0) return null;
  const { part, pin } = other;
  const pins = definitionOf(part.kind).pins;
  const isShort = pins.length === 2 && pins[0]?.name === pin;
  const expected = isShort ? `V_${part.name}` : `V_${part.name}_${pin}`;
  const isOurs = same(name, expected) && inner.startsWith(lowerName(`${part.name}_${pin}_i`));
  return isOurs ? { source, part, pin } : null;
}

/**
 * The probes that write a `.save` line, and the meters that they need; `null` if
 * the line asks for something that probes do not show.
 */
export function readSave(
  line: string,
  parts: Part[],
): { probes: Probe[]; meters: Meter[] } | null {
  const probes: Probe[] = [];
  const meters: Meter[] = [];
  const nodes = new Set(parts.flatMap((part) => Object.values(part.nodes)));
  for (const word of wordsOf(line).slice(1)) {
    const [, type = "", name = ""] = /^([vi])\(([^\s,()]+)\)$/i.exec(word) ?? [];
    if (type.toLowerCase() === "v" && nodes.has(lowerName(name)) && name !== GROUND) {
      probes.push({ node: lowerName(name) });
      continue;
    }
    if (type.toLowerCase() !== "i") return null;
    const meter = findMeter(parts, name);
    if (meter) meters.push(meter);
    const own = parts.find((part) => same(part.name, name));
    const isKnown = own?.kind === "voltage-source" || own?.kind === "inductor";
    if (meter) probes.push({ part: meter.part, pin: meter.pin });
    else if (own && isKnown) probes.push({ part: own, pin: definitionOf(own.kind).pins[0]?.name ?? "" });
    else return null;
  }
  return probes.length > 0 ? { probes, meters } : null;
}
