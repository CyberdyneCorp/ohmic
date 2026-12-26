/** Draws parts that wires connect: places, wires and labels, without a place on the sheet yet. */

import type { GridPoint, SchematicComponent } from "../../contracts";
import { type Box, pinsOf } from "../model/geometry";
import { measuredBy } from "../model/netlist";
import type { Piece } from "../model/wires";
import type { Item, NodePoint } from "./items";
import { componentOf } from "./labelled";
import type { Nets } from "./nets";
import type { Part, Probe } from "./plan";
import { boxesAt, Placement, type Spot, type Style } from "./place";
import { Router, type Terminal } from "./route";
import { boxesOfTag, boxOfPiece, pointsOn, type Strand, type Tag, Tagger } from "./tags";

export interface Cluster {
  items: Item[];
  /** In the order of the items. */
  spots: Spot[];
  pieces: Piece[];
  tags: Tag[];
  /** Nodes whose wires found no way, so that labels connect them. */
  broken: number;
  /** Places that the search for wires looked at. */
  work: number;
}

/** What the tags of a drawing are for. */
export interface Wishes {
  labelled: ReadonlySet<string>;
  /** Those of this cluster. */
  probes: Probe[];
}

export interface Effort {
  /** Drawings to choose from. */
  attempts: number;
  /** How often each part looks for a better place. */
  passes: number;
  /** More drawings, with more room, if something still covers something else. */
  retries: number;
  isLarge: boolean;
  /** Whether nobody sees the drawing. */
  isSketch?: boolean;
}

const ROUTE_ROUNDS = 2;

/** The items as the signal reaches them. */
function orderOf(items: Item[]): number[] {
  return items
    .map((_, index) => index)
    .sort((a, b) => (items[a]?.level ?? 0) - (items[b]?.level ?? 0));
}

/** The places of the parts of one drawing, before it has wires. */
export function startPlacement(items: Item[], nets: Nets, passes: number, seed: number, style: Style): Placement {
  const placement = new Placement(items, nets.names.length, seed, style);
  // The first drawing takes the best place each time, the others try some that are not.
  placement.run(orderOf(items), passes, seed === 0 ? 0 : 0.25);
  return placement;
}

/** Adds wires, labels and probes to placed parts. */
export function wireUp(items: Item[], spots: Spot[], nets: Nets, wishes: Wishes): Cluster {
  const hard = spots.flatMap((spot) => boxesAt(spot, spot.pose.hard));
  const soft = spots.flatMap((spot) => boxesAt(spot, spot.pose.soft));
  const at = (spot: Spot, points: NodePoint[]) =>
    points.map(({ x, y, node }) => ({ x: x + spot.x, y: y + spot.y, node }));
  const points = spots.flatMap((spot) => at(spot, spot.pose.points));
  const pins = terminalsOf(spots);
  const numbers = [...pins.keys()];
  const terminals = numbers.map((number) => pins.get(number) ?? []);
  const router = new Router({ hard, soft, points }, terminals.flat());
  const drawn = router.run(terminals, terminals.length > 1 ? ROUTE_ROUNDS : 0);
  const strands: Strand[] = [];
  const strandsToLabel: Strand[] = [];
  let broken = 0;
  drawn.forEach(({ pieces, parted }, index) => {
    const name = nets.names[numbers[index] ?? 0] ?? "";
    const own = terminals[index] ?? [];
    const strand = { node: nets.idOf(name), name, pieces, pins: own };
    strands.push(strand);
    if (parted.length > 0) broken++;
    const islands = parted.map((island) => own.filter((_, at) => island.includes(at)));
    if (parted.length > 0) strandsToLabel.push(...islands.map((pins) => pieceOf(strand, pins)));
    else if (wishes.labelled.has(name)) strandsToLabel.push(strand);
  });
  const tagger = new Tagger(hard, soft, points, strands);
  const tags = [
    ...wishes.probes.flatMap((probe) => ("node" in probe ? [] : currentTag(tagger, items, spots, probe))),
    ...strandsToLabel.flatMap((strand) => tagger.addLabel(strand, sideOf(strand.name, nets)) ?? []),
    ...wishes.probes.flatMap((probe) => {
      if (!("node" in probe)) return [];
      const node = nets.idOf(probe.node);
      const own = strands.find(({ name }) => name === probe.node);
      // On a rail there are only the pins and their marks.
      const bare = { node, name: probe.node, pins: points.filter((point) => point.node === node), pieces: [] };
      return tagger.addVoltageProbe(own ?? bare, probe) ?? [];
    }),
  ];
  return { items, spots, tags, broken, work: router.work, pieces: drawn.flatMap(({ pieces }) => pieces) };
}

/** The pins of each net that has wires. */
function terminalsOf(spots: Spot[]): Map<number, Terminal[]> {
  const pins = new Map<number, Terminal[]>();
  for (const { pose, x, y } of spots) {
    for (const pin of pose.pins) {
      if (pin.net < 0) continue;
      pins.set(pin.net, [...(pins.get(pin.net) ?? []), { ...pin, x: x + pin.x, y: y + pin.y }]);
    }
  }
  return pins;
}

function currentTag(
  tagger: Tagger,
  items: Item[],
  spots: Spot[],
  probe: Extract<Probe, { pin: string }>,
): Tag[] {
  const spot = spots[items.findIndex(({ part }) => part === probe.part)];
  if (!spot) return [];
  const component = componentAt(probe.part, spot);
  const at = pinsOf(component).find(({ pin }) => pin === probe.pin)?.at;
  return at ? [tagger.addCurrentProbe(at, measuredBy(component, probe.pin).signal, probe)] : [];
}

export const componentAt = (part: Part, { pose, x, y }: Spot, id = ""): SchematicComponent => ({
  ...componentOf(part, id),
  ...{ at: { x, y }, rotation: pose.rotation, mirrored: pose.mirrored },
});

/** The part of a net that is connected to one group of pins. */
function pieceOf(strand: Strand, group: Terminal[]): Strand {
  const reached = [...group] as GridPoint[];
  const pieces: Piece[] = [];
  let left = strand.pieces;
  for (;;) {
    const isHere = (piece: Piece) => {
      const points = pointsOn(piece);
      return reached.some(({ x, y }) => points.some((point) => point.x === x && point.y === y));
    };
    const found = left.filter(isHere);
    if (found.length === 0) return { ...strand, pieces, pins: group };
    pieces.push(...found);
    reached.push(...found.flatMap(({ from, to }) => [from, to]));
    left = left.filter((piece) => !found.includes(piece));
  }
}

/** Where a label belongs: at the right for the last net of the signal, at the left for the first. */
function sideOf(name: string, nets: Nets): number {
  if (nets.isOutput(name)) return 1;
  return nets.levelOf(name) === 0 ? -1 : 0;
}

/** Everything that a cluster covers. */
export function boxesOf({ spots, pieces, tags }: Cluster): Box[] {
  return [
    ...spots.flatMap((spot) => boxesAt(spot, [...spot.pose.hard, ...spot.pose.soft])),
    ...[...pieces, ...tags.flatMap(({ stub }) => stub)].map((piece) => boxOfPiece(piece)),
    ...tags.flatMap(boxesOfTag),
  ];
}
