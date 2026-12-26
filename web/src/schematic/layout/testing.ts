/** Circuits for tests. */

import type { ComponentKind } from "../../contracts";
import { definitionOf } from "../model/catalogue";
import { shapeOf } from "../model/block";
import { componentOf } from "./labelled";
import { randomNumbers } from "./place";
import type { Part, Plan } from "./plan";

export const planWith = (parts: Part[]): Plan => ({
  ...{ title: "Test", parts, probes: [], directives: ".op", notes: [] },
});

const KINDS: ComponentKind[] = [
  ...(["resistor", "resistor", "resistor", "capacitor", "capacitor", "inductor"] as const),
  ...(["diode", "npn", "pnp", "nmos", "pmos-body", "opamp", "voltage-source", "block"] as const),
];

/** `count` parts between nodes that are mostly near each other, as in stages of an amplifier. */
export function randomParts(count: number, seed: number): Part[] {
  const random = randomNumbers(seed);
  const nodes = Math.max(2, Math.round(count * 0.6));
  const nodeNear = (place: number): string => {
    const lot = random();
    if (lot < 0.25) return "0";
    if (lot < 0.35) return "vcc";
    const node = Math.round(place + (random() - 0.5) * 5);
    return `n${Math.min(nodes, Math.max(1, node))}`;
  };
  const parts = Array.from({ length: count - 1 }, (_, index): Part => {
    const kind = KINDS[Math.floor(random() * KINDS.length)] ?? "resistor";
    const { prefix } = definitionOf(kind);
    const place = (index / count) * nodes;
    const part = { kind, name: `${prefix}${index + 1}`, values: {}, nodes: {} };
    const { pins } = shapeOf(componentOf(part, ""));
    return {
      ...part,
      nodes: Object.fromEntries(pins.map(({ name }) => [name, nodeNear(place)])),
    };
  });
  const supply = { wave: "DC", value: "12", ac: "" };
  const source: Part = {
    ...{ kind: "voltage-source", name: "Vcc", values: supply },
    nodes: { plus: "vcc", minus: "0" },
  };
  return [source, ...parts];
}
