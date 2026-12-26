/**
 * The ways that charges take through a symbol: a few lines between its pins and
 * points inside. Units are those of `view/symbols.ts`, ten for a grid step.
 */

import type { ComponentKind, GridPoint } from "../../contracts";

export interface Leg {
  /** Pins by their names, and points inside with a `*` in front. */
  from: string;
  to: string;
  path: GridPoint[];
  /** Nothing is drawn between these two points of the path, counted from 0. */
  gap?: readonly [number, number];
}

/** x, y, x, y and so on. */
function line(...numbers: number[]): GridPoint[] {
  const points: GridPoint[] = [];
  for (let at = 0; at + 1 < numbers.length; at += 2) {
    points.push({ x: numbers[at] ?? 0, y: numbers[at + 1] ?? 0 });
  }
  return points;
}

/** Half circles behind each other, each as five short lines. */
function coils(count: number, at: (along: number, out: number) => GridPoint): GridPoint[] {
  const points: GridPoint[] = [];
  for (let coil = 0; coil < count; coil++) {
    for (let step = 1; step <= 5; step++) {
      const angle = (Math.PI * step) / 5;
      points.push(at(6 * coil + 3 - 3 * Math.cos(angle), 3 * Math.sin(angle)));
    }
  }
  return points;
}

const straight = (from: string, to: string): Leg[] => [{ from, to, path: line(0, 0, 40, 0) }];

const FIRST_HALF = line(0, 0, 10, 0, 11.7, -5, 15, 5, 18.3, -5, 20, 0);
const SECOND_HALF = line(20, 0, 21.7, 5, 25, -5, 28.3, 5, 30, 0, 40, 0);

const inductor = [
  ...line(0, 0, 8, 0),
  ...coils(4, (along, out) => ({ x: 8 + along, y: -out })),
  ...line(40, 0),
];
const winding = (outer: number, inner: number, side: 1 | -1): GridPoint[] => [
  ...line(outer, 0, inner, 0, inner, 8),
  ...coils(4, (along, out) => ({ x: inner + side * out, y: 8 + along })),
  ...line(inner, 40, outer, 40),
];

/** A transistor with two leads at the right and one that controls it. */
function transistor(upper: string, control: string, lower: string, shape: [GridPoint[], GridPoint[], Leg]): Leg[] {
  const [up, down, lead] = shape;
  return [
    { from: upper, to: "*", path: up },
    { from: "*", to: lower, path: down },
    { ...lead, from: control, to: "*" },
  ];
}

const bipolar = (upper: string, lower: string): Leg[] =>
  transistor(upper, "b", lower, [
    line(30, -20, 30, -13.5, 13, -4, 13, 0),
    line(13, 0, 13, 4, 30, 13.5, 30, 20),
    { from: "", to: "", path: line(0, 0, 13, 0) },
  ]);

const mosfet = (upper: string, lower: string): Leg[] =>
  transistor(upper, "g", lower, [
    line(30, -20, 30, -8, 15, -8, 15, 0),
    line(15, 0, 15, 8, 30, 8, 30, 20),
    // The insulator between the gate and the channel.
    { from: "", to: "", path: line(0, 0, 10, 0, 15, 0), gap: [1, 2] },
  ]);

const jfet = (upper: string, lower: string): Leg[] =>
  transistor(upper, "g", lower, [
    line(30, -20, 30, -6, 14, -6, 14, 0),
    line(14, 0, 14, 6, 30, 6, 30, 20),
    { from: "", to: "", path: line(0, 0, 14, 0) },
  ]);

/** Only the kinds that carry current. Those of a block enter its box and are not seen inside. */
const SKELETONS: Partial<Record<ComponentKind, Leg[]>> = {
  resistor: [{ from: "a", to: "b", path: [...FIRST_HALF, ...SECOND_HALF.slice(1)] }],
  potentiometer: [
    { from: "a", to: "*", path: FIRST_HALF },
    { from: "*", to: "b", path: SECOND_HALF },
    { from: "wiper", to: "*", path: line(20, -20, 20, 0) },
  ],
  capacitor: [{ from: "a", to: "b", path: line(0, 0, 17.5, 0, 22.5, 0, 40, 0), gap: [1, 2] }],
  inductor: [{ from: "a", to: "b", path: inductor }],
  transformer: [
    { from: "p1", to: "p2", path: winding(0, 9, 1) },
    { from: "s1", to: "s2", path: winding(40, 31, -1) },
  ],
  switch: straight("a", "b"),
  "voltage-source": straight("plus", "minus"),
  "current-source": straight("from", "to"),
  diode: straight("anode", "cathode"),
  zener: straight("anode", "cathode"),
  led: straight("anode", "cathode"),
  npn: bipolar("c", "e"),
  pnp: bipolar("e", "c"),
  nmos: mosfet("d", "s"),
  pmos: mosfet("s", "d"),
  "nmos-body": [...mosfet("d", "s"), { from: "b", to: "*", path: line(40, 0, 15, 0) }],
  "pmos-body": [...mosfet("s", "d"), { from: "b", to: "*", path: line(40, 0, 15, 0) }],
  njf: jfet("d", "s"),
  pjf: jfet("s", "d"),
  // Its supplies are not drawn, so what the output gives begins inside.
  opamp: [
    { from: "plus", to: "*plus", path: line(0, 20, 13, 20) },
    { from: "minus", to: "*minus", path: line(0, 0, 13, 0) },
    { from: "*out", to: "out", path: line(28, 10, 50, 10) },
  ],
};

export const skeletonOf = (kind: ComponentKind): readonly Leg[] => SKELETONS[kind] ?? [];
