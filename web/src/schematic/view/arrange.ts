/**
 * Finds places for all words of a drawing, so that they cover neither wires nor
 * parts nor each other. Names and values of parts come first and do not depend
 * on results, so they stay where they are when a simulation ends.
 */

import { lowerName } from "../model/case";
import type { GridPoint, SchematicComponent } from "../../contracts";
import type { Net } from "../model/connectivity";
import { type Box, bodyOf, overlap } from "../model/geometry";
import { elementName } from "../model/names";
import type { Circuit } from "../model/netlist";
import type { Piece } from "../model/wires";
import {
  boxOfWords,
  flagBox,
  hasWords,
  placesForValue,
  placesForWords,
  type Words,
} from "./labels";
import { widthOfText } from "./lettering";
import { readingBox } from "./parts";
import { boxesOfProbe } from "./probes";

/** The text for a measured signal, or an empty one if it is not known. */
export type Show = (signal: string) => string;

export interface Reading extends GridPoint {
  text: string;
  /** What it measures. */
  signal: string;
}

export interface Arrangement {
  /** By the id of a component: its name and value, and what was measured. */
  words: Map<string, Words[]>;
  /** The voltages of the nets. */
  readings: Reading[];
}

const NODE_READINGS = 40;
/** Values change with time, and stay where they are. So they get the room of a long one. */
const LONG_VALUE = "-88.8 mV";
/** Voltages that are not known yet, to keep room for them. */
export const longVoltage: Show = (signal) => (signal.startsWith("v(") ? LONG_VALUE : "");
/** Most values need no more than this. */
const SHORT_VALUE = "88.8 V";
const wider = (text: string, other: string): string =>
  widthOfText(text, false) < widthOfText(other, false) ? other : text;
const widest = (text: string): string => wider(text, LONG_VALUE);
/** Half the room that a wire takes across. */
const WIRE = 0.2;
/** Overlaps up to this area do not show. */
const TOUCH = 0.05;

/** `taken` is what else stands on the sheet. */
export function arrange(
  circuit: Circuit,
  signals: ReadonlyMap<string, string>,
  show: Show,
  taken: readonly Box[] = [],
): Arrangement {
  const { components, wires } = circuit.document;
  const room = new Room();
  for (const box of taken) room.take(box);
  for (const wire of wires) room.take(boxOfWire(wire), wire.id);
  for (const component of components) {
    for (const box of fixedBoxes(component, signals.get(component.id) ?? "")) {
      room.take(box, component.id);
    }
  }
  const words = new Map<string, Words[]>();
  const parts = components.filter(hasWords);
  for (const part of parts) {
    const own = room.choose(placesForWords(part), (place) => place.map(boxOfWords), new Set([part.id]));
    words.set(part.id, own);
  }
  for (const part of parts) {
    const signal = `i(${lowerName(elementName(part))})`;
    const text = show(signal);
    const own = words.get(part.id) ?? [];
    if (text === "") continue;
    const place = room.choose(placesForValue(part, own, text), (one) => [
      boxOfWords({ ...one, text: widest(text) }),
    ]);
    words.set(part.id, [...own, { ...place, signal }]);
  }
  return { words, readings: nodeReadings(circuit, show, room) };
}

/** What stays where it is: symbols, flags, and the words of probes with room for a value. */
function fixedBoxes(component: SchematicComponent, signal: string): Box[] {
  if (component.kind === "label") return [flagBox(component)];
  if (!component.kind.endsWith("probe")) return [bodyOf(component)];
  return boxesOfProbe(component, signal && widest(signal));
}

function boxOfWire({ from, to }: Piece): Box {
  return {
    left: Math.min(from.x, to.x) - WIRE,
    right: Math.max(from.x, to.x) + WIRE,
    top: Math.min(from.y, to.y) - WIRE,
    bottom: Math.max(from.y, to.y) + WIRE,
  };
}

/** The voltage of each net, on one of its wires. */
function nodeReadings({ nets, names }: Circuit, show: Show, room: Room): Reading[] {
  return nets.slice(0, NODE_READINGS).flatMap((net) => {
    const name = names.get(net) ?? "";
    // A probe shows the voltage itself.
    const isProbed = net.pins.some(({ component }) => component.kind === "voltage-probe");
    const signal = `v(${name})`;
    const text = name === "0" || isProbed ? "" : show(signal);
    if (text === "") return [];
    // It may cover the wires that it is about.
    const own = new Set(net.wires.map(({ id }) => id));
    const find = (places: GridPoint[], least: string) =>
      room.find(places, (place) => [readingBox(wider(text, least), place)], own);
    // A place on a wire of the net counts more than room for the longest value:
    // elsewhere the voltage would seem to be that of another net.
    const along = placesAlong(net);
    const at = find(along, LONG_VALUE) ?? find(along, SHORT_VALUE) ?? find(placesOnNet(net), "");
    // Better none than one that hides a part: the table of results has them all.
    return at ? [{ text, signal, ...at }] : [];
  });
}

/** Places around a pin, the nearest first. */
const AROUND: [x: number, y: number][] = [
  ...[-1.3, 1.3].map((y): [number, number] => [0, y]),
  ...[-1.3, 0, 1.3].flatMap((y): [number, number][] => [[-2.6, y], [2.6, y]]),
  // Beyond a flag at the pin.
  ...[-2.95, 2.95].flatMap((y): [number, number][] => [[0, y], [-2.6, y], [2.6, y]]),
  ...[-1.3, 1.3].flatMap((y): [number, number][] => [[-3.7, y], [3.7, y]]),
];

/** On the wires, the longest first. */
function placesAlong({ wires }: Net): GridPoint[] {
  const length = ({ from, to }: Piece) =>
    Math.abs(from.x - to.x) + Math.abs(from.y - to.y) + (from.y === to.y ? 0.5 : 0);
  const longest = [...wires].sort((a, b) => length(b) - length(a));
  return longest.flatMap(({ from, to }) =>
    [0.5, 0.3, 0.7, 0.15, 0.85].map((share) => ({
      x: from.x + share * (to.x - from.x),
      y: from.y + share * (to.y - from.y),
    })),
  );
}

/** On the wires, then close to them; beside a pin if there are none. */
function placesOnNet(net: Net): GridPoint[] {
  const along = placesAlong(net);
  const close = along.flatMap(({ x, y }) => [
    ...[-0.95, 0.95].map((by) => ({ x, y: y + by })),
    ...[-2, 2].map((by) => ({ x: x + by, y })),
  ]);
  const beside = AROUND.flatMap(([dx, dy]) =>
    net.pins.map(({ at }) => ({ x: at.x + dx, y: at.y + dy })),
  );
  return [...along, ...close, ...beside];
}

/** The size of the squares by which taken places are found again. */
const CELL = 8;

/** What is taken on the sheet, and by what. */
class Room {
  readonly #cells = new Map<string, { box: Box; owner: string }[]>();

  take(box: Box, owner = ""): void {
    for (const key of cellsOf(box)) {
      const cell = this.#cells.get(key);
      if (cell) cell.push({ box, owner });
      else this.#cells.set(key, [{ box, owner }]);
    }
  }

  /** Takes the first place that covers nothing. */
  find<Place>(places: Place[], boxesOf: (place: Place) => Box[], own?: ReadonlySet<string>): Place | null {
    const found = places.find((place) => this.#cost(boxesOf(place), own) <= TOUCH);
    if (found === undefined) return null;
    for (const box of boxesOf(found)) this.take(box);
    return found;
  }

  /** Takes the first place that covers nothing, or the one that covers least. */
  choose<Place>(places: Place[], boxesOf: (place: Place) => Box[], own?: ReadonlySet<string>): Place {
    let best: { place: Place; cost: number } | null = null;
    for (const place of places) {
      const cost = this.#cost(boxesOf(place), own);
      if (!best || cost < best.cost - TOUCH) best = { place, cost };
      if (cost <= TOUCH) break;
    }
    if (!best) throw new Error("there is no place to choose from");
    for (const box of boxesOf(best.place)) this.take(box);
    return best.place;
  }

  #cost(boxes: Box[], own?: ReadonlySet<string>): number {
    return boxes.reduce((sum, box) => sum + this.#covered(box, own), 0);
  }

  #covered(box: Box, own: ReadonlySet<string> = new Set()): number {
    const found = new Set(cellsOf(box).flatMap((key) => this.#cells.get(key) ?? []));
    let area = 0;
    for (const taken of found) if (!own.has(taken.owner)) area += overlap(box, taken.box);
    return area;
  }
}

function cellsOf({ left, right, top, bottom }: Box): string[] {
  const keys: string[] = [];
  for (let x = Math.floor(left / CELL); x <= Math.floor(right / CELL); x++) {
    for (let y = Math.floor(top / CELL); y <= Math.floor(bottom / CELL); y++) keys.push(`${x},${y}`);
  }
  return keys;
}
