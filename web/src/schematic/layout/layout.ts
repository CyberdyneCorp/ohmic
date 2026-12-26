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

/** Nets with more pins than this get labels. The first that leaves no tangle is taken. */
const MOST_PINS = [9, 5, 3, 2];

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
  const count = plan.parts.length;
  const effort = effortFor(count);
  // Of a large circuit there is only one attempt, which is no more work than a sketch.
  const first = effort.isLarge ? effort : SKETCH;
  let best: { drawn: SchematicDocument; overlap: number } | null = null;
  for (const most of MOST_PINS) {
    const nets = netsOfParts(plan.parts, most);
    const isLast = most === MOST_PINS.at(-1);
    const sketch = count > SIMPLE && !isLast ? drawWith(plan, nets, first) : null;
    if (sketch && measure(sketch).crossings > 4 + count / 4) continue;
    if (sketch && effort.isLarge) return sketch;
    const drawn = drawWith(plan, nets, effort);
    const { overlap } = measure(drawn);
    if (best === null || overlap < best.overlap) best = { drawn, overlap };
    if (overlap === 0 || effort.isLarge) break;
  }
  return best?.drawn ?? drawWith(plan, netsOfParts(plan.parts, 2), effort);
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
    return bestCluster(members, nets, { labelled, probes: own }, effort);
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

function bestCluster(items: Item[], nets: Nets, wishes: Wishes, effort: Effort): Cluster {
  const { attempts, retries, passes, isLarge } = effort;
  let best = { cluster: null as Cluster | null, cost: Number.POSITIVE_INFINITY, overlap: 0 };
  const attempt = (seed: number, isRoomy: boolean) => {
    const placement = startPlacement(items, nets, passes, seed, { isLarge, isRoomy });
    const rounds = isRoomy && !effort.isSketch ? REPAIRS : 0;
    let [last, stuck] = [Number.POSITIVE_INFINITY, 0];
    for (let round = 0; round <= rounds; round++) {
      const cluster = wireUp(items, placement.spots, nets, wishes);
      const { cost, overlap, collisions } = judge(cluster);
      if (cost < best.cost) best = { cluster, cost, overlap };
      stuck = overlap < last ? 0 : stuck + 1;
      last = overlap;
      if (overlap === 0 || stuck === 2) return;
      if (round < rounds) placement.repair(collisions.map(({ box }) => box));
    }
  };
  for (let seed = 0; seed < (items.length === 1 ? 1 : attempts); seed++) attempt(seed, isLarge);
  for (let seed = 0; seed < retries && best.overlap > 0; seed++) attempt(seed, true);
  if (!best.cluster) throw new Error("a cluster needs an attempt");
  return best.cluster;
}

/** What a drawing is worth, the less the better. */
function judge(cluster: Cluster): Pick<Quality, "overlap" | "collisions"> & { cost: number } {
  const parts = cluster.items.map(({ part }) => part);
  const probes = cluster.tags.flatMap(({ probe }) => probe ?? []);
  const plan = { ...{ title: "", directives: "", notes: [] }, parts, probes };
  const { crossings, bends, length, overlap, collisions, size } = measure(compose(plan, [cluster]));
  const poses = cluster.spots.reduce((sum, { pose }) => sum + pose.cost, 0);
  const [width, height] = size;
  const shape = Math.max(0, height * 1.1 - width) + Math.max(0, width - height * 3.5);
  const wires = length + 3 * bends + 12 * crossings + 60 * cluster.broken;
  const cost = wires + 60 * overlap + 15 * collisions.length + 1.2 * poses + 0.5 * shape + 0.02 * width * height;
  return { cost, overlap, collisions };
}
