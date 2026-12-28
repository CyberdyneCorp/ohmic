/**
 * What the nodes of a circuit are for a drawing: ground and supplies, which get
 * marks instead of wires; the height at which a node belongs, between the
 * supplies; and how far the signal has come when it reaches it.
 */

import type { ComponentKind } from "../../contracts";
import { isBox, sidesOfPart } from "../model/block";
import { parseNumber } from "../model/values";
import { GROUND, type Part } from "./plan";

const SUPPLY_NAME = /^\+?v?(cc|dd|ee|ss|pp|bat|supply|\+|-)\w*$|^v[+-]?\d+v?\d*$/i;
/** With more pins than this a net gets labels: its wires would hide the others. */
const MOST_PINS = 9;

export interface Nets {
  isGround(node: string): boolean;
  isRail(node: string): boolean;
  isNegative(node: string): boolean;
  isSupply(node: string): boolean;
  /** The number of a net that gets wires, or -1. */
  numberOf(node: string): number;
  /** Different for every node, and never 0. */
  idOf(node: string): number;
  /** From -1 at a negative supply over 0 at ground to 1 at a positive one. */
  heightOf(node: string): number;
  /** Parts from the source of the signal. */
  levelOf(node: string): number;
  /** Whether nothing takes the signal further from here. */
  isOutput(node: string): boolean;
  /** The nodes with a number, in the order of the numbers. */
  names: string[];
  /** Sources that only make a supply. */
  supplies: Set<Part>;
}

/** Pins between which a direct current can flow. */
const PATHS: Partial<Record<ComponentKind, [string, string][]>> = {
  ...{ resistor: [["a", "b"]], inductor: [["a", "b"]] },
  potentiometer: [["a", "wiper"], ["wiper", "b"]],
  transformer: [["p1", "p2"], ["s1", "s2"]],
  ...{ switch: [["a", "b"]], diode: [["anode", "cathode"]], zener: [["anode", "cathode"]] },
  ...{ led: [["anode", "cathode"]], "current-source": [["from", "to"]] },
  "voltage-source": [["plus", "minus"]],
  ...{ npn: [["c", "e"]], pnp: [["c", "e"]], nmos: [["d", "s"]], pmos: [["d", "s"]] },
  ...{ "nmos-body": [["d", "s"]], "pmos-body": [["d", "s"]], njf: [["d", "s"]], pjf: [["d", "s"]] },
};

/** Pins that take a signal without giving one. */
const INPUTS: Partial<Record<ComponentKind, string[]>> = {
  ...{ npn: ["b"], pnp: ["b"], njf: ["g"], pjf: ["g"], nmos: ["g"], pmos: ["g"] },
  ...{ "nmos-body": ["g", "b"], "pmos-body": ["g", "b"], switch: ["on", "ref"] },
  opamp: ["plus", "minus"],
  ...{ inverter: ["a"], buffer: ["a"], flipflop: ["d", "clk"] },
  ...{ and: ["a", "b"], nand: ["a", "b"], or: ["a", "b"], nor: ["a", "b"], xor: ["a", "b"] },
};

function inputsOf(part: Part): string[] {
  if (!isBox(part.kind)) return INPUTS[part.kind] ?? [];
  const [left, right] = sidesOfPart(part);
  // The ends of a part with two nodes are no input and output.
  return right.length === 0 || left[0] === "+" ? [] : left;
}

const isSource = ({ kind }: Part): boolean => kind === "voltage-source" || kind === "current-source";

function pinCounts(parts: Part[]): Map<string, number> {
  const counts = new Map<string, number>();
  for (const { nodes } of parts) {
    for (const node of Object.values(nodes)) counts.set(node, (counts.get(node) ?? 0) + 1);
  }
  return counts;
}

/** The sources of supplies, by the node that each feeds, with its sign. */
function findSupplies(parts: Part[], counts: Map<string, number>): Map<string, { part: Part; isNegative: boolean }> {
  const supplies = new Map<string, { part: Part; isNegative: boolean }>();
  for (const part of parts) {
    const { plus = "", minus = "" } = part.nodes;
    if (part.kind !== "voltage-source" || part.values["wave"] !== "DC" || part.values["ac"]) continue;
    const isUpsideDown = plus === GROUND;
    if (plus === minus || (!isUpsideDown && minus !== GROUND)) continue;
    const node = isUpsideDown ? minus : plus;
    const others = (counts.get(node) ?? 0) - 1;
    if (supplies.has(node) || others < 1 || (others < 2 && !SUPPLY_NAME.test(node))) continue;
    const isBelow = (parseNumber(part.values["value"] ?? "") ?? 1) < 0;
    supplies.set(node, { part, isNegative: isBelow !== isUpsideDown });
  }
  return supplies;
}

/** Solves a network of equal resistors: every node is the mean of its neighbours. */
function findHeights(parts: Part[], fixed: Map<string, number>): Map<string, number> {
  const neighbours = new Map<string, string[]>();
  const connect = (a: string, b: string) => neighbours.set(a, [...(neighbours.get(a) ?? []), b]);
  for (const { kind, nodes } of parts) {
    for (const [a, b] of PATHS[kind] ?? []) {
      const [from = "", to = ""] = [nodes[a], nodes[b]];
      connect(from, to);
      connect(to, from);
    }
  }
  const heights = new Map(fixed);
  for (let round = 0; round < 60; round++) {
    for (const [node, others] of neighbours) {
      if (fixed.has(node)) continue;
      const sum = others.reduce((total, other) => total + (heights.get(other) ?? 0), 0);
      heights.set(node, sum / others.length);
    }
  }
  return heights;
}

/** The nodes of the parts where the signal starts. */
function firstNodes(parts: Part[], supplies: Set<Part>): string[] {
  const sources = parts.filter((part) => isSource(part) && !supplies.has(part));
  const isSignal = ({ values }: Part) => values["wave"] !== "DC" || (values["ac"] ?? "") !== "";
  const first = sources.some(isSignal) ? sources.filter(isSignal) : sources;
  const start = first.length > 0 ? first : parts.slice(0, 1);
  return start.flatMap(({ nodes }) => Object.values(nodes));
}

/** For each node, those that parts drive from there. */
function drivenNodes(parts: Part[]): Map<string, string[]> {
  const driven = new Map<string, string[]>();
  for (const part of parts) {
    const inputs = inputsOf(part);
    const outputs = Object.entries(part.nodes).flatMap(([pin, node]) => (inputs.includes(pin) ? [] : [node]));
    for (const node of new Set(Object.values(part.nodes))) {
      driven.set(node, [...(driven.get(node) ?? []), ...outputs]);
    }
  }
  return driven;
}

/** The length of the shortest way of the signal from the sources to every node. */
function findLevels(parts: Part[], isRail: (node: string) => boolean, supplies: Set<Part>): Map<string, number> {
  const levels = new Map<string, number>();
  const driven = drivenNodes(parts);
  let edge = firstNodes(parts, supplies);
  for (let level = 0; edge.length > 0; level++) {
    const reached = new Set(edge.filter((node) => !levels.has(node) && !isRail(node)));
    for (const node of reached) levels.set(node, level);
    edge = [...reached].flatMap((node) => driven.get(node) ?? []);
  }
  return levels;
}

export function netsOfParts(parts: Part[], mostPins = MOST_PINS): Nets {
  const counts = pinCounts(parts);
  const supplies = findSupplies(parts, counts);
  const isLarge = (node: string) => (counts.get(node) ?? 0) > mostPins;
  const isRail = (node: string) => node === GROUND || supplies.has(node) || isLarge(node);
  const fixed = new Map([[GROUND, 0]]);
  for (const [node, { isNegative }] of supplies) fixed.set(node, isNegative ? -1 : 1);
  const owners = new Set([...supplies.values()].map(({ part }) => part));
  const heights = findHeights(parts, fixed);
  const levels = findLevels(parts, isRail, owners);
  const names = [...counts.keys()].filter((node) => node !== "" && !isRail(node));
  const numbers = new Map(names.map((name, index) => [name, index]));
  const last = Math.max(1, ...levels.values());
  const ids = new Map([...counts.keys()].map((name, index) => [name, index + 1]));
  return {
    idOf: (node) => ids.get(node) ?? ids.size + 1,
    isGround: (node) => node === GROUND,
    isRail,
    isSupply: (node) => supplies.has(node),
    isNegative: (node) => supplies.get(node)?.isNegative ?? false,
    numberOf: (node) => numbers.get(node) ?? -1,
    heightOf: (node) => heights.get(node) ?? 0,
    levelOf: (node) => levels.get(node) ?? 0,
    isOutput: (node) => /^(v?out\w*|vo)$/i.test(node) || (levels.get(node) ?? 0) === last,
    names,
    supplies: owners,
  };
}
