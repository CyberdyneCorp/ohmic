/** Digital parts of a netlist: `N` elements whose module stands in a file beside it. */

import type { ElementText, SchematicDocument } from "../../contracts";
import { definitionOf, EACH_BIT, ONE_PIN } from "../model/catalogue";
import { lowerName } from "../model/case";
import { filesIn } from "../model/elements";
import { delayText, GATES_FILE, GATES_TEXT, gateModule, gateOf } from "../model/gates";
import { bitNames, LEVELS, logicPins, pairsOf, sourceOf } from "../model/logic";
import { isExpression, mistakeIn, parseNumber, writeNumber } from "../model/values";
import { modulesIn } from "../model/verilog";
import type { Part, Plan, Probe } from "./plan";
import { firstWord } from "./words";

interface Source {
  /** The name of the module as its file has it. */
  module: string;
  file: string;
  text: string;
}

/** The modules by their names in lower case, because netlists do not tell it from upper case. */
export type Modules = ReadonlyMap<string, Source>;

/** The modules that the `.hdl` lines of a netlist make known. */
export function modulesOf(lines: string[], files: Record<string, string>): Modules {
  const modules = new Map<string, Source>();
  for (const file of filesIn(lines.join("\n"))) {
    const text = Object.hasOwn(files, file) ? files[file] : undefined;
    if (text === undefined || !/^[\w.-]+\.s?v$/i.test(file)) continue;
    for (const module of modulesIn(text)) {
      if (!modules.has(lowerName(module))) modules.set(lowerName(module), { module, file, text });
    }
  }
  return modules;
}

/** Whether the parts give this `.hdl` line again. */
export const isWritten = (line: string, parts: Part[]): boolean =>
  filesIn(line).some((file) => parts.some((part) => fileOf(part) === file));

function fileOf(part: Part): string | null {
  if (gateModule(part.kind)) return GATES_FILE;
  return part.kind === "module" ? sourceOf(part).file : null;
}

/** The text after the nodes. Brackets around the bits of a vector change nothing. */
function tailOf({ name, pieces }: ElementText): string | null {
  const [head = "", ...others] = pieces;
  const isPlain = [head.slice(name.length), ...others.slice(0, -1)].every((piece) => /^[\s[\]]*$/.test(piece));
  return isPlain ? (others.at(-1) ?? "").replace(/^[\s\]]+/, "").trim() : null;
}

/** A gate or a block with its Verilog, or `null` if its ports cannot be read here. */
export function digitalPart(element: ElementText, modules: Modules): Part | null {
  const [name, rest] = firstWord(tailOf(element) ?? "");
  const source = modules.get(lowerName(name));
  const pairs = pairsOf(rest);
  if (!source || !pairs) return null;
  const gate = source.file === GATES_FILE && source.text === GATES_TEXT ? gatePart(element, source.module, pairs) : null;
  return gate ?? modulePart(element, source, pairs);
}

/** The whole picoseconds of a gate as seconds, as `delayText` made them; `null` for a number that it would not give again. */
function secondsOf(delay: string): string | null {
  const value = parseNumber(delay);
  if (value !== null) {
    const seconds = writeNumber(value * 1e-12);
    return Number(delayText(seconds)) === value ? seconds : null;
  }
  const [, inner] = /^\{\((.*)\)\*1e12\}$/.exec(delay) ?? [];
  return inner === undefined ? null : `{${inner}}`;
}

function gatePart(element: ElementText, module: string, pairs: Map<string, string>): Part | null {
  const kind = gateOf(module);
  if (!kind) return null;
  const { parameters, pins } = definitionOf(kind);
  const delay = secondsOf(pairs.get("delay") ?? "10000");
  if (delay === null || pins.length !== element.nodes.length) return null;
  const values: Record<string, string> = { ...LEVELS, ...Object.fromEntries(pairs), delay };
  const isKnown = Object.entries(values).every(([key, value]) => {
    const parameter = parameters.find((one) => one.key === key);
    return parameter && mistakeIn(parameter, value) === null;
  });
  return isKnown ? { kind, name: element.name, values, nodes: nodesOf(element, pins.map((pin) => pin.name)) } : null;
}

const nodesOf = ({ nodes }: ElementText, pins: string[]): Record<string, string> =>
  Object.fromEntries(pins.map((pin, index) => [pin, nodes[index]?.name ?? ""]));

function modulePart(
  element: ElementText,
  { module, file, text }: Source,
  pairs: Map<string, string>,
): Part | null {
  const others = new Map(pairs);
  const level = (key: string): string => {
    const value = others.get(key) ?? "";
    const isLevel = parseNumber(value) !== null || isExpression(value);
    if (isLevel) others.delete(key);
    return isLevel ? value : (LEVELS[key] ?? "");
  };
  const levels = { vhigh: level("vhigh"), vlow: level("vlow") };
  const more = [...others].map(([key, value]) => `${key}=${value}`).join(" ");
  const values = { module, file, source: text, vectors: EACH_BIT, ...levels, more };
  const { pins } = logicPins({ values });
  if (pins.length === 0 || pins.length !== element.nodes.length) return null;
  return { kind: "module", name: element.name, values, nodes: nodesOf(element, pins.map(({ name }) => name)) };
}

/** Gives vectors one pin again where the old drawing has it and the nodes still are the bits of one bus. */
export function withBuses(plan: Plan, old: SchematicDocument): Plan {
  const drawn = new Map(old.components.map((one) => [lowerName(one.name.trim()), one]));
  const changed = new Map<Part, Part>();
  const buses = new Map<string, number>();
  for (const part of plan.parts) {
    const before = drawn.get(lowerName(part.name));
    if (part.kind !== "module" || before?.kind !== "module" || before.values["vectors"] === EACH_BIT) continue;
    const bused = asBuses(part, buses);
    if (bused) changed.set(part, bused);
  }
  if (changed.size === 0) return plan;
  const now = (part: Part): Part => changed.get(part) ?? part;
  const probes = plan.probes.map((probe) => ("pin" in probe ? { ...probe, part: now(probe.part) } : probe));
  return { ...plan, parts: plan.parts.map(now), probes: withBusProbes(probes, buses) };
}

/** One probe for all bits of a bus, where they follow each other. */
function withBusProbes(probes: Probe[], buses: ReadonlyMap<string, number>): Probe[] {
  const nodes = probes.map((probe) => ("node" in probe ? probe.node : ""));
  const found = [...probes];
  for (const [name, width] of [...buses].reverse()) {
    const bits = bitNames(name, width);
    const at = nodes.findIndex((_, start) => bits.every((bit, index) => nodes[start + index] === bit));
    if (at < 0) continue;
    nodes.splice(at, width, name);
    found.splice(at, width, { node: name });
  }
  return found;
}

/** Adds the buses that it finds, with their widths. */
function asBuses(part: Part, buses: Map<string, number>): Part | null {
  const values = { ...part.values, vectors: ONE_PIN };
  const names = Object.values(part.nodes);
  const nodes: Record<string, string> = {};
  let at = 0;
  for (const { name, width } of logicPins({ values }).pins) {
    const bits = names.slice(at, at + width);
    at += width;
    const base = width === 1 ? (bits[0] ?? "") : (bits.at(-1) ?? "").replace(/0$/, "");
    if (bitNames(base, width).join(" ") !== bits.join(" ")) return null;
    nodes[name] = base;
    if (width > 1) buses.set(base, width);
  }
  return { ...part, values, nodes };
}
