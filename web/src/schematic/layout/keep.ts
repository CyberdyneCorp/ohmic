/**
 * What of an old drawing can stay when the circuit changed: parts with the same
 * name and kind keep their places, and wires stay where all that they connect
 * still belongs together.
 */

import { lowerName } from "../model/case";
import type {
  GridPoint,
  SchematicComponent,
  SchematicDocument,
  SchematicWire,
} from "../../contracts";
import { pinsText, sidesOf } from "../model/block";
import { isElement } from "../model/catalogue";
import { findNets } from "../model/connectivity";
import { addStatements, Statements } from "../model/elements";
import { keyOf, onWire, passes, pinsOf, samePoint } from "../model/geometry";
import { readCircuit } from "../model/netlist";
import { componentOf } from "./labelled";
import { GROUND, type Part, type Plan } from "./plan";

/** Wires and pins that are connected without the help of labels. */
export interface KeptStrand {
  /** The name of the node now. */
  name: string;
  wires: SchematicWire[];
  pins: GridPoint[];
  /** Whether a ground symbol or a label says which node it is. */
  isMarked: boolean;
}

export interface Kept {
  /** In the order of the plan; `null` for new parts. */
  parts: (SchematicComponent | null)[];
  strands: KeptStrand[];
  /** Ground symbols, labels and probes on the strands. */
  others: SchematicComponent[];
}

const isMarker = ({ kind }: SchematicComponent): boolean => kind === "ground" || kind === "label";

/** The pins of a block at each side, however they were typed. */
const sidesText = (block: SchematicComponent): string =>
  sidesOf(pinsText(block)).map((side) => side.join(" ")).join("|");

/** Which old component each part is, or `null` if the drawings have too little in common. */
export function matchParts({ parts }: Plan, old: SchematicDocument): Map<Part, SchematicComponent> | null {
  const elements = old.components.filter(({ kind }) => isElement(kind));
  const byName = new Map(elements.map((one) => [lowerName(one.name.trim()), one]));
  const matches = new Map<Part, SchematicComponent>();
  for (const part of parts) {
    const found = byName.get(lowerName(part.name));
    if (!found || found.kind !== part.kind) continue;
    if (part.kind === "block" && sidesText(found) !== sidesText(componentOf(part, ""))) continue;
    matches.set(part, found);
  }
  const isSimilar = matches.size > 0 && 2 * matches.size >= parts.length && 2 * matches.size >= elements.length;
  return isSimilar && agreement(matches, old) > 0.5 ? withoutShorts(matches) : null;
}

/** Pins that touched may have different nodes now. Then one of the parts has to move. */
function withoutShorts(matches: Map<Part, SchematicComponent>): Map<Part, SchematicComponent> {
  const nodes = new Map<string, string>();
  const kept = new Map<Part, SchematicComponent>();
  for (const [part, component] of matches) {
    const places = pinsOf(component).map(({ pin, at }) => [keyOf(at), part.nodes[pin] ?? ""] as const);
    if (places.some(([key, node]) => (nodes.get(key) ?? node) !== node)) continue;
    kept.set(part, component);
    for (const [key, node] of places) nodes.set(key, node);
  }
  return kept;
}

/** The share of pins whose node has the same name as before, so that another circuit is drawn anew. */
function agreement(matches: Map<Part, SchematicComponent>, old: SchematicDocument): number {
  const { nodes } = readCircuit(old);
  let [same, all] = [0, 0];
  for (const [part, { id }] of matches) {
    for (const [pin, node] of Object.entries(part.nodes)) {
      all++;
      if (nodes[id]?.[pin] === node) same++;
    }
  }
  return all === 0 ? 1 : same / all;
}

/** The old values, if they give the same statements: `4k7` need not become `4.7k`. */
function valuesFor(part: Part, old: SchematicComponent): Record<string, string> {
  const linesOf = (values: Record<string, string>) => {
    const statements = new Statements();
    addStatements(statements, { ...old, name: part.name, values }, (pin) => pin);
    return statements.lines().join("\n");
  };
  return linesOf(old.values) === linesOf(part.values) ? old.values : part.values;
}

/** Nets as far as wires and touching pins connect them. */
function strandsOf(document: SchematicDocument) {
  // Every mark becomes a label of its own name, so that names connect nothing.
  const components = document.components.map((component) =>
    isMarker(component) ? { ...component, kind: "label" as const, name: `mark ${component.id}` } : component,
  );
  return findNets({ ...document, components });
}

export function keep(plan: Plan, old: SchematicDocument, matches: Map<Part, SchematicComponent>): Kept {
  const nodes = new Map([...matches].map(([part, { id }]) => [id, part.nodes]));
  const marks = new Map(old.components.map((component) => [component.id, component]));
  const measured = measuredPlaces(plan, matches);
  const strands: KeptStrand[] = [];
  const others: SchematicComponent[] = [];
  for (const { pins, wires } of strandsOf(old)) {
    const own = pins.filter(({ component }) => nodes.has(component.id));
    const names = new Set(own.map(({ component, pin }) => nodes.get(component.id)?.[pin] ?? ""));
    const [name] = names;
    if (name === undefined || names.size > 1) continue;
    const held = pins.filter(({ component }) => !isElement(component.kind));
    const kept = held.flatMap(({ component: { id, kind }, at }) =>
      kind === "current-probe" && !measured.has(keyOf(at)) ? [] : renamed(marks.get(id), name),
    );
    const ends = [...own.map(({ at }) => at), ...kept.map(({ at }) => at)];
    strands.push({
      name,
      wires: withoutLooseEnds(wires, ends),
      pins: own.map(({ at }) => at),
      isMarked: kept.some(isMarker),
    });
    others.push(...kept);
  }
  const parts = plan.parts.map((part) => {
    const found = matches.get(part);
    return found ? { ...found, name: part.name, values: valuesFor(part, found) } : null;
  });
  return { parts, strands, others };
}

/** Pins of old parts that have a current probe now. */
function measuredPlaces({ probes }: Plan, matches: Map<Part, SchematicComponent>): Set<string> {
  const places = probes.flatMap((probe) => {
    const part = "pin" in probe ? matches.get(probe.part) : undefined;
    return part && "pin" in probe ? pinsOf(part).filter(({ pin }) => pin === probe.pin) : [];
  });
  return new Set(places.map(({ at }) => keyOf(at)));
}

/** A mark with the name that its node has now. A ground symbol cannot have another one. */
function renamed(mark: SchematicComponent | undefined, name: string): SchematicComponent[] {
  if (!mark) return [];
  if (mark.kind.endsWith("probe")) return [mark];
  if (mark.kind === "ground") return name === GROUND ? [mark] : [];
  if (name === GROUND) return [{ ...mark, name: "0" }];
  return [lowerName(mark.name.trim()) === name ? mark : { ...mark, name }];
}

/** Takes away what led only to parts that are gone. */
function withoutLooseEnds(wires: SchematicWire[], ends: GridPoint[]): SchematicWire[] {
  const isHeld = (end: GridPoint, own: SchematicWire, all: SchematicWire[]) =>
    ends.some((point) => samePoint(point, end)) || all.some((wire) => wire !== own && onWire(wire, end));
  for (let left = wires; ; ) {
    const next = left.flatMap((wire) => {
      const isTied = [wire.from, wire.to].map((end) => isHeld(end, wire, left));
      if (isTied.every(Boolean)) return [wire];
      return shortened(wire, isTied, ends, left);
    });
    if (next.length === left.length && next.every((wire, index) => wire === left[index])) return left;
    left = next;
  }
}

/** The part of a wire with a loose end that still leads somewhere. */
function shortened(
  wire: SchematicWire,
  [isFrom]: boolean[],
  ends: GridPoint[],
  all: SchematicWire[],
): SchematicWire[] {
  const joints = [...ends, ...all.flatMap(({ from, to }) => [from, to])].filter((point) => passes(wire, point));
  const [loose, tied] = isFrom ? [wire.to, wire.from] : [wire.from, wire.to];
  const far = ({ x, y }: GridPoint) => Math.abs(x - loose.x) + Math.abs(y - loose.y);
  const [nearest] = joints.sort((a, b) => far(a) - far(b));
  return nearest && !samePoint(nearest, tied) ? [{ ...wire, from: tied, to: nearest }] : [];
}
