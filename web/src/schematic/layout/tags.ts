/**
 * Labels and voltage probes on drawn wires. Each goes to the free place that
 * looks most usual: outputs point right at the end of a wire, inputs left, and
 * others stand above a wire. A short piece of wire leads to a place further off.
 */

import type { GridPoint, Rotation, SchematicComponent } from "../../contracts";
import { type Box, bodyOf, boxAround, keyOf } from "../model/geometry";
import type { Piece } from "../model/wires";
import { boxOfWords, directionOf, labelBox, LINE } from "../view/labels";
import { probeWords } from "../view/probes";
import { Crowd } from "./crowd";
import type { NodePoint } from "./items";
import type { Probe } from "./plan";

export interface Tag {
  kind: "label" | "ground" | "voltage-probe" | "current-probe";
  /** The node of a label, or the signal of a probe. */
  name: string;
  at: GridPoint;
  rotation: Rotation;
  mirrored: boolean;
  /** From the wire of the net to the tag, or empty. */
  stub: Piece[];
  /** What a probe is for. */
  probe?: Probe;
}

/** The wires and pins of a net, or those of a piece of it. */
export interface Strand {
  node: number;
  name: string;
  pieces: Piece[];
  pins: GridPoint[];
}

const WIRE = 0.2;
const INSET = 0.25;
const TOUCH = 0.05;
/** Labels stand on wires, so a wire beside one covers it only with its middle. */
const STUB = 0.12;
/** Prices for covering a unit of these. */
export const WEIGHT = { hard: 60, wire: 60, word: 60 };
const LONGEST_STUB = 12;

interface Way extends GridPoint {
  rotation: Rotation;
}

/** A tag at a place, with the room that it takes. */
interface Offer {
  tag: Tag;
  boxes: Box[];
  price: number;
}

interface Place {
  /** Where the tag is connected to its wire. */
  start: GridPoint;
  at: GridPoint;
  way: Way;
  stub: Piece[];
}

const WAYS: Way[] = [
  { x: 1, y: 0, rotation: 0 },
  { x: 0, y: -1, rotation: 270 },
  { x: -1, y: 0, rotation: 180 },
  { x: 0, y: 1, rotation: 90 },
];

/** The room of a wire, with `by` at each side of its middle. */
export const boxOfPiece = ({ from, to }: Piece, by = WIRE): Box => {
  const { left, right, top, bottom } = boxAround([from, to]);
  return { left: left - by, right: right + by, top: top - by, bottom: bottom + by };
};

/** A box without its edge near the wire, where it covers nothing. */
const awayFrom = ({ left, top, right, bottom }: Box, { x, y }: GridPoint): Box => ({
  left: Math.abs(left - x) < INSET ? left + INSET : left + TOUCH,
  right: Math.abs(right - x) < INSET ? right - INSET : right - TOUCH,
  top: Math.abs(top - y) < INSET ? top + INSET : top + TOUCH,
  bottom: Math.abs(bottom - y) < INSET ? bottom - INSET : bottom - TOUCH,
});

const lengthOf = (pieces: Piece[]): number =>
  pieces.reduce((sum, { from, to }) => sum + Math.abs(from.x - to.x) + Math.abs(from.y - to.y), 0);

export function pointsOn({ from, to }: Piece): GridPoint[] {
  const length = Math.abs(to.x - from.x) + Math.abs(to.y - from.y);
  const [dx, dy] = [Math.sign(to.x - from.x), Math.sign(to.y - from.y)];
  return Array.from({ length: length + 1 }, (_, step) => ({
    x: from.x + step * dx,
    y: from.y + step * dy,
  }));
}

export class Tagger {
  readonly #crowd = new Crowd();
  readonly #symbols = new Crowd();
  readonly #tags = new Crowd();
  /** By place: the node there, or -1 where wires of two nets cross. */
  readonly #nodes = new Map<string, number>();
  /** Places that have a tag. */
  readonly #used = new Set<string>();

  constructor(hard: Box[], soft: Box[], points: NodePoint[], strands: Strand[]) {
    for (const box of hard) {
      this.#crowd.take(box, WEIGHT.hard);
      this.#symbols.take(box, 1);
    }
    for (const box of soft) this.#crowd.take(box, WEIGHT.word);
    for (const point of points) this.#mark(point, point.node);
    for (const { pieces, node } of strands) for (const piece of pieces) this.#take(piece, node);
  }

  #mark(point: GridPoint, node: number): void {
    const key = keyOf(point);
    const there = this.#nodes.get(key) ?? node;
    this.#nodes.set(key, there === node ? node : -1);
  }

  #take(piece: Piece, node: number): void {
    for (const point of pointsOn(piece)) this.#mark(point, node);
    this.#crowd.take(boxOfPiece(piece), WEIGHT.wire);
  }

  /** `side` is where the net lies among the others: 1 for outputs, -1 for inputs. */
  addLabel(strand: Strand, side: number): Tag | null {
    const { name } = strand;
    return this.#best(strand, (at, { x, y, rotation }) => {
      const isSide = side !== 0 && x === side;
      const price = isSide ? 0 : y < 0 ? 3 : y > 0 ? 6 : 4;
      const tag: Tag = { kind: "label", name, at, rotation, mirrored: false, stub: [] };
      // At the end of the drawing where it is read.
      return [{ tag, boxes: boxesOfTag(tag), price: price - (isSide ? 0.05 * side * at.x : 0) }];
    });
  }

  /** A ground symbol. */
  addGround(strand: Strand): Tag | null {
    return this.#best(strand, (at, { y }) => {
      const tag: Tag = { kind: "ground", name: "0", at, rotation: 0, mirrored: false, stub: [] };
      return [{ tag, boxes: boxesOfTag(tag), price: y > 0 ? 0 : 4 }];
    });
  }

  addVoltageProbe(strand: Strand, probe: Probe): Tag | null {
    const name = `v(${strand.name})`;
    return this.#best(strand, (at) =>
      [false, true].map((mirrored) => {
        const tag: Tag = { ...{ kind: "voltage-probe", name, at, rotation: 0, mirrored }, stub: [], probe };
        const price = (mirrored ? 2 : 0) + (this.#isUsedNear(at) ? 8 : 0) - 0.02 * at.x;
        return { tag, boxes: boxesOfTag(tag), price };
      }),
    );
  }

  #isUsedNear({ x, y }: GridPoint): boolean {
    const near = [{ x: 0, y: 0 }, ...WAYS].map((way) => ({ x: x + way.x, y: y + way.y }));
    return near.some((place) => this.#used.has(keyOf(place)));
  }

  /** The ring of a current probe has its place, but the words go where they cover least. */
  addCurrentProbe(at: GridPoint, name: string, probe: Probe): Tag {
    const offers = ([0, 90, 180, 270] as const).flatMap((rotation) =>
      [false, true].map((mirrored): Offer => {
        const tag: Tag = { ...{ kind: "current-probe", name, at, rotation, mirrored }, stub: [], probe };
        const boxes = boxesOfTag(tag);
        const taken = boxes.reduce((sum, box) => sum + this.#costOf(box, at), 0);
        return { tag, boxes, price: taken + (rotation === 0 ? 0 : 2) + (mirrored ? 1 : 0) };
      }),
    );
    const [best] = offers.sort((a, b) => a.price - b.price) as [Offer];
    this.#takeRoom(best.boxes);
    return best.tag;
  }

  #takeRoom(boxes: Box[]): void {
    for (const box of boxes) {
      this.#crowd.take(box, WEIGHT.hard);
      this.#tags.take(box, WEIGHT.hard);
    }
  }

  /** What a tag at a place covers. Where it touches the wire that is nothing, but another tag is. */
  #costOf(box: Box, at: GridPoint): number {
    return this.#crowd.cost(awayFrom(box, at)) + this.#tags.cost(box);
  }

  #best(strand: Strand, offers: (at: GridPoint, way: Way) => Offer[]): Tag | null {
    let best: Offer | null = null;
    let least = Number.POSITIVE_INFINITY;
    for (const { start, at, way, stub } of this.#places(strand)) {
      const lead = stub.length > 0 ? 2 + lengthOf(stub) : 0;
      const taken = stub.map((piece) => boxOfPiece(piece, STUB)).reduce((sum, box) => sum + this.#crowd.cost(awayFrom(box, start)), 0);
      for (const { tag, boxes, price } of offers(at, way)) {
        let cost = price + lead + taken;
        for (const box of cost < least ? boxes : []) cost += this.#costOf(box, at);
        if (cost < least) [best, least] = [{ tag: { ...tag, stub }, boxes, price }, cost];
      }
    }
    if (!best) return null;
    this.#used.add(keyOf(best.tag.at));
    this.#takeRoom(best.boxes);
    for (const piece of best.tag.stub) this.#take(piece, strand.node);
    return best.tag;
  }

  /** Every place on the wires of a net, and those that a short wire could reach. */
  #places(strand: Strand): Place[] {
    return this.#pointsOf(strand).flatMap((start) =>
      WAYS.flatMap((way) => {
        const places: Place[] = [{ start, at: start, way, stub: [] }];
        for (let reach = 1; reach <= LONGEST_STUB; reach++) {
          const at = { x: start.x + reach * way.x, y: start.y + reach * way.y };
          if (this.#nodes.has(keyOf(at)) || this.#isSolid(at)) break;
          places.push({ start, at, way, stub: [{ from: start, to: at }] });
        }
        return places;
      }),
    );
  }

  #isSolid({ x, y }: GridPoint): boolean {
    const near = { left: x - TOUCH, right: x + TOUCH, top: y - TOUCH, bottom: y + TOUCH };
    return this.#symbols.cost(near) > 0.9 * (2 * TOUCH) ** 2;
  }

  #pointsOf({ pieces, pins, node }: Strand): GridPoint[] {
    const all = new Map<string, GridPoint>();
    for (const point of [...pins, ...pieces.flatMap(pointsOn)]) {
      const key = keyOf(point);
      if (this.#nodes.get(key) === node) all.set(key, point);
    }
    return [...all.values()];
  }
}

/** The room of anything that is no part. `name` is the signal of a probe. */
export function boxesOfTag(tag: Tag): Box[] {
  const { x, y } = tag.at;
  if (tag.kind === "label") return [labelBox(tag.name, tag.at, directionOf(tag))];
  if (tag.kind === "ground") return [{ left: x - 0.8, top: y, right: x + 0.8, bottom: y + 1.6 }];
  return boxesOfProbe(tag, tag.name);
}

export function boxesOfProbe(
  { kind, at, rotation, mirrored }: Pick<SchematicComponent, "kind" | "at" | "rotation" | "mirrored">,
  signal: string,
): Box[] {
  const component = { id: "", name: "", values: {}, kind, at, rotation, mirrored };
  const words = boxOfWords(probeWords(component, signal));
  return [bodyOf(component), { ...words, top: words.top - LINE }];
}
