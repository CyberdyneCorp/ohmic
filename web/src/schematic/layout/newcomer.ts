/** Finds a place for a new part among those that stay where they are. */

import { keyOf } from "../model/geometry";
import { Crowd } from "./crowd";
import { type Item, itemOf, type Pose } from "./items";
import { boxesAt, type Spot } from "./place";
import type { Part } from "./plan";
import type { Scene } from "./scene";
import { boxOfPiece, WEIGHT } from "./tags";

/** How far from a pin of the same node a pin of the part can go. */
const REACH = 9;
/** What a bend is worth, in lengths of wire. */
const BEND = 3;
/** Room that parts keep from wires which they are not connected to. */
const APART = 0.5;

/** `probed` are the pins that have a current probe. */
export function placeFor(part: Part, scene: Scene, probed: string[]): Spot {
  const item = itemOf(part, scene.nets, probed);
  const crowd = crowdOf(scene);
  const taken = new Map(scene.points.map((point) => [keyOf(point), point]));
  const isShort = ({ pose, x, y }: Spot) =>
    pose.points.some((point) => {
      const there = taken.get(keyOf({ x: x + point.x, y: y + point.y }));
      return there !== undefined && (there.node !== point.node || there.isAlone === true || point.isAlone === true);
    });
  let best: Spot | null = null;
  let least = Number.POSITIVE_INFINITY;
  for (const spot of candidates(item, scene)) {
    let cost = spot.pose.cost + distance(spot, scene);
    if (cost >= least || isShort(spot)) continue;
    for (const box of boxesAt(spot, [...spot.pose.hard, ...spot.pose.soft])) cost += crowd.cost(box);
    if (cost < least) [best, least] = [spot, cost];
  }
  return best ?? aside(item, scene);
}

function crowdOf({ hard, soft, pieces }: Scene): Crowd {
  const crowd = new Crowd();
  for (const box of hard) crowd.take(box, WEIGHT.hard);
  for (const box of soft) crowd.take(box, WEIGHT.word);
  for (const piece of pieces) crowd.take(boxOfPiece(piece, APART), WEIGHT.wire);
  return crowd;
}

function* candidates({ part, poses }: Item, { nets, strands }: Scene): Generator<Spot> {
  const names = new Set(Object.values(part.nodes).filter((node) => !nets.isRail(node)));
  const near = strands.filter(({ name }) => names.has(name)).flatMap(({ pins }) => pins);
  const pins = poses.flatMap((pose) => pose.pins.map((pin) => ({ pose, pin })));
  for (const { pose, pin } of pins) {
    for (const at of near) {
      for (let dx = -REACH; dx <= REACH; dx++) {
        for (let dy = -REACH; dy <= REACH; dy++) {
          yield { pose, x: at.x + dx - pin.x, y: at.y + dy - pin.y };
        }
      }
    }
  }
}

/** How far the pins are from the nearest places of their nodes. */
function distance({ pose, x, y }: Spot, { points }: Scene): number {
  let sum = 0;
  for (const pin of pose.pins) {
    if (pin.net < 0) continue;
    let least = Number.POSITIVE_INFINITY;
    for (const point of points) {
      if (point.node !== pin.node) continue;
      const [dx, dy] = [Math.abs(point.x - x - pin.x), Math.abs(point.y - y - pin.y)];
      least = Math.min(least, dx + dy + (dx > 0 && dy > 0 ? BEND : 0));
    }
    if (least < Number.POSITIVE_INFINITY) sum += least;
  }
  return sum;
}

/** Below everything, for a part that has no neighbour or finds no room. */
function aside({ poses }: Item, { hard, soft, pieces }: Scene): Spot {
  const pose = poses.reduce((a: Pose, b: Pose) => (b.cost < a.cost ? b : a));
  const all = [...hard, ...soft, ...pieces.map((piece) => boxOfPiece(piece))];
  const own = [...pose.hard, ...pose.soft];
  const left = Math.min(...(all.length > 0 ? all : own).map((box) => box.left));
  const bottom = Math.max(0, ...all.map((box) => box.bottom));
  const x = Math.ceil(left - Math.min(...own.map((box) => box.left)));
  const y = Math.ceil(bottom + 2 - Math.min(...own.map((box) => box.top)));
  // Rounding may give -0, which a saved drawing does not have.
  return { pose, x: x + 0, y: y + 0 };
}
