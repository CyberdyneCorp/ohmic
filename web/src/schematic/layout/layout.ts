/**
 * Draws a circuit of which only the connections are known.
 *
 * Parts that wires connect make a cluster. Each cluster is drawn several times
 * from different starts, the best drawing is kept, and the clusters are put side
 * by side. Ground and supplies are no wires but marks at every pin.
 */

import type { SchematicDocument } from "../../contracts";
import { readCircuit } from "../model/netlist";
import { type Cluster, type Effort, startPlacement, type Wishes, wireUp } from "./cluster";
import { compose } from "./compose";
import { type Item, itemOf } from "./items";
import { namesToLabel } from "./labelled";
import { measure, type Quality } from "./measure";
import { type Nets, netsOfParts } from "./nets";
import { packed } from "./pack";
import { type Part, type Plan, type Probe, probedPins } from "./plan";

/** With more parts than this there are only labels: wires would show nothing. */
const MOST_WIRED = 400;

/** How often parts that something covers look for another place. */
const REPAIRS = 4;

/** By the number of all parts, so that a drawing takes less than about a second. */
function effortFor(parts: number): Effort {
  const isLarge = parts > 40;
  if (parts <= 12) return { attempts: 12, passes: 6, retries: 20, isLarge };
  if (parts <= 25) return { attempts: 6, passes: 6, retries: 10, isLarge };
  if (parts <= 40) return { attempts: 3, passes: 4, retries: 3, isLarge };
  return { attempts: 1, passes: parts <= 120 ? 4 : 2, retries: parts <= 120 ? 2 : 1, isLarge };
}

/**
 * After this much work on a drawing there is no further attempt, whatever `Effort` allows. Counted are
 * grid points that were looked at, so that the same netlist gives the same drawing on every computer.
 * A million of them take about 60 ms.
 */
const WORK = { small: 8e6, large: 24e6 };
/** Looking at a place for a wire takes as long as looking at this many grid points for a part. */
const LOOK = 10;

/** Nets with more pins than this get labels. The first that leaves no tangle is taken. */
const MOST_PINS = [9, 5, 3];
/** If all of them do. */
const FEWEST = 2;

const SKETCH: Effort = { attempts: 1, passes: 2, retries: 0, isLarge: true, isSketch: true };
/** Up to here there is nothing to entangle. */
const SIMPLE = 8;

export function drawPlan(plan: Plan): SchematicDocument {
  const { parts } = plan;
  const drawn = parts.length > MOST_WIRED ? null : drawWired(plan);
  const isRight = drawn !== null && isFaithful(drawn, plan);
  return isRight ? drawn : drawWith(plan, netsOfParts(parts, 0), effortFor(parts.length));
}

/** Gives labels to more and more nets, until few wires cross and nothing covers anything. */
function drawWired(plan: Plan): SchematicDocument {
  const effort = effortFor(plan.parts.length);
  return effort.isLarge ? drawOfLarge(plan, effort) : drawOfSmall(plan, effort);
}

const isEntangled = (drawn: SchematicDocument, { parts }: Plan): boolean =>
  measure(drawn).crossings > 4 + parts.length / 4;

/** There is only one attempt, which is no more work than a sketch. */
function drawOfLarge(plan: Plan, effort: Effort): SchematicDocument {
  for (const most of MOST_PINS) {
    const drawn = drawWith(plan, netsOfParts(plan.parts, most), effort);
    if (!isEntangled(drawn, plan)) return drawn;
  }
  return drawWith(plan, netsOfParts(plan.parts, FEWEST), effort);
}

/** The best drawing with some choice of labels, where a sketch tells which are not worth it. */
function drawOfSmall(plan: Plan, effort: Effort): SchematicDocument {
  const isPromising = (nets: Nets) =>
    plan.parts.length <= SIMPLE || !isEntangled(drawWith(plan, nets, SKETCH), plan);
  let best: SchematicDocument | null = null;
  let least = Number.POSITIVE_INFINITY;
  for (const most of MOST_PINS) {
    const nets = netsOfParts(plan.parts, most);
    if (!isPromising(nets)) continue;
    const drawn = drawWith(plan, nets, effort);
    const { overlap } = measure(drawn);
    if (overlap === 0) return drawn;
    if (overlap < least) [best, least] = [drawn, overlap];
  }
  const last = drawWith(plan, netsOfParts(plan.parts, FEWEST), effort);
  return best && least <= measure(last).overlap ? best : last;
}

/** Whether every pin has the node that it should have, and every current probe one pin. */
export function isFaithful(document: SchematicDocument, { parts, probes: wanted }: Plan): boolean {
  const { nodes, probes } = readCircuit(document);
  const isShown = wanted.every(
    (probe) =>
      "node" in probe ||
      probes.some(
        ({ target }) => target?.component.name === probe.part.name && target.pin === probe.pin,
      ),
  );
  return isShown && parts.every((part, index) => {
    const own = nodes[document.components[index]?.id ?? ""] ?? {};
    return Object.entries(part.nodes).every(([pin, node]) => own[pin] === node);
  });
}

function drawWith(plan: Plan, nets: Nets, effort: Effort): SchematicDocument {
  const { parts, probes } = plan;
  const items = parts.map((part) => itemOf(part, nets, probedPins(plan, part)));
  const labelled = namesToLabel(parts, railsOf(parts, nets));
  const groups = clustersOf(items, nets);
  const owners = probes.map((probe) => ownerOf(probe, groups));
  const clusters = groups.map((members) => {
    const own = probes.filter((_, index) => owners[index] === members);
    const work = (effort.isLarge ? WORK.large : WORK.small) * (members.length / items.length);
    return bestCluster(members, nets, { labelled, probes: own }, { ...effort, work });
  });
  return compose(plan, packed(clusters, nets));
}

/** The first group with the part or the node of a probe. */
const ownerOf = (probe: Probe, groups: Item[][]): Item[] | undefined =>
  groups.find((items) =>
    items.some(({ part }) =>
      "node" in probe ? Object.values(part.nodes).includes(probe.node) : part === probe.part,
    ),
  );

const railsOf = (parts: Part[], nets: Nets): string[] =>
  parts.flatMap(({ nodes }) => Object.values(nodes)).filter((node) => nets.isRail(node));

/** Items that share a net with wires. */
function clustersOf(items: Item[], nets: Nets): Item[][] {
  const parents = new Map<string, string>();
  const find = (node: string): string => {
    let root = node;
    for (let next = parents.get(root); next !== undefined; next = parents.get(root)) root = next;
    return root;
  };
  const wired = ({ part }: Item) => Object.values(part.nodes).filter((node) => !nets.isRail(node));
  for (const item of items) {
    const [first, ...others] = wired(item).map(find);
    for (const other of others) if (first !== undefined && find(other) !== find(first)) parents.set(find(other), find(first));
  }
  const clusters = new Map<string, Item[]>();
  items.forEach((item, index) => {
    const [first] = wired(item);
    const key = first === undefined ? ` ${index}` : find(first);
    clusters.set(key, [...(clusters.get(key) ?? []), item]);
  });
  return [...clusters.values()];
}

interface Limited extends Effort {
  /** What is left of the work on a cluster. */
  work: number;
}

function bestCluster(items: Item[], nets: Nets, wishes: Wishes, effort: Limited): Cluster {
  const { attempts, retries, isLarge } = effort;
  let best: Judged | null = null;
  const attempt = (seed: number, isRoomy: boolean) => {
    for (const drawing of drawingsFrom(seed, isRoomy, items, nets, wishes, effort)) {
      if (!best || drawing.cost < best.cost) best = drawing;
    }
    return best;
  };
  let found = attempt(0, isLarge);
  for (let seed = 1; seed < (items.length === 1 ? 1 : attempts) && effort.work > 0; seed++) found = attempt(seed, isLarge);
  const isPoor = () => found !== null && found.overlap > 0 && effort.work > 0;
  for (let seed = 0; seed < retries && isPoor(); seed++) found = attempt(seed, true);
  if (!found) throw new Error("a cluster needs an attempt");
  return found.cluster;
}

/** One start, and what comes of it when parts that something covers move away. */
function* drawingsFrom(
  seed: number,
  isRoomy: boolean,
  items: Item[],
  nets: Nets,
  wishes: Wishes,
  effort: Limited,
): Generator<Judged> {
  const { passes, isLarge, isSketch } = effort;
  const placement = startPlacement(items, nets, passes, seed, { isLarge, isRoomy });
  const rounds = isRoomy && !isSketch ? REPAIRS : 0;
  let [last, stuck] = [Number.POSITIVE_INFINITY, 0];
  for (let round = 0; ; round++) {
    const cluster = wireUp(items, placement.spots, nets, wishes);
    effort.work -= placement.takeWork() + LOOK * cluster.work;
    const drawing = judge(cluster);
    yield drawing;
    stuck = drawing.overlap < last ? 0 : stuck + 1;
    last = drawing.overlap;
    if (last === 0 || stuck === 2 || round === rounds || effort.work <= 0) return;
    placement.repair(drawing.collisions.map(({ box }) => box));
  }
}

interface Judged extends Pick<Quality, "overlap" | "collisions"> {
  cluster: Cluster;
  cost: number;
}

/** What a drawing is worth, the less the better. */
function judge(cluster: Cluster): Judged {
  const parts = cluster.items.map(({ part }) => part);
  const probes = cluster.tags.flatMap(({ probe }) => probe ?? []);
  const plan = { ...{ title: "", directives: "", notes: [] }, parts, probes };
  const { crossings, bends, length, overlap, collisions, size } = measure(compose(plan, [cluster]));
  const poses = cluster.spots.reduce((sum, { pose }) => sum + pose.cost, 0);
  const [width, height] = size;
  const shape = Math.max(0, height * 1.1 - width) + Math.max(0, width - height * 6);
  const wires = length + 3 * bends + 12 * crossings + 60 * cluster.broken;
  const cost = wires + 60 * overlap + 15 * collisions.length + 1.2 * poses + 0.5 * shape + 0.02 * width * height;
  return { cluster, cost, overlap, collisions };
}
