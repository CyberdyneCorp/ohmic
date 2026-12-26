/** Connects the strands of a changed drawing, by wires where it can and else by labels. */

import { Router } from "./route";
import type { Marked, Scene } from "./scene";
import { pointsOn, type Strand } from "./tags";

export interface Joined {
  /** Every node with all its wires, or with a part of them if they are apart. */
  strands: Strand[];
  /** Those of the strands that need a label or a ground symbol. */
  unnamed: Strand[];
}

/** `labelled` are nodes that need a label even in one piece. */
export function joinStrands(scene: Scene, labelled: ReadonlySet<string>): Joined {
  const router = new Router(scene, scene.terminals);
  const byName = new Map<string, Marked[]>();
  for (const strand of scene.strands) {
    router.adopt(strand.pieces, strand.node);
    byName.set(strand.name, [...(byName.get(strand.name) ?? []), strand]);
  }
  const joined: Joined = { strands: [], unnamed: [] };
  for (const [name, own] of byName) {
    const marked = own.filter(({ isMarked }) => isMarked);
    const loose = own.filter(({ isMarked }) => !isMarked);
    // Marks connect already what has them, and every pin of a rail gets one.
    const isByMarks = scene.nets.isGround(name) || (scene.nets.isRail(name) && marked.length > 0);
    const found = isByMarks
      ? { islands: [...own], pieces: [] }
      : wired(router, [...(marked.length > 0 ? [merged(marked)] : []), ...loose]);
    scene.pieces.push(...found.pieces);
    joined.strands.push(...found.islands);
    const needsName = isByMarks || found.islands.length > 1 || labelled.has(name);
    if (needsName) joined.unnamed.push(...found.islands.filter(({ isMarked }) => !isMarked));
  }
  return joined;
}

/** Strands that are one, with other wires besides. */
function merged(strands: Marked[], more: Strand["pieces"] = []): Marked {
  const [first] = strands as [Marked];
  return {
    ...{ node: first.node, name: first.name },
    pins: strands.flatMap(({ pins }) => pins),
    pieces: [...strands.flatMap(({ pieces }) => pieces), ...more],
    isMarked: strands.some(({ isMarked }) => isMarked),
  };
}

function wired(router: Router, strands: Marked[]): { islands: Marked[]; pieces: Strand["pieces"] } {
  const places = strands.map(({ pins, pieces }) => [...pins, ...pieces.flatMap(pointsOn)]);
  const { pieces, parted } = router.join(strands[0]?.node ?? 0, places);
  if (parted.length === 0) return { islands: [merged(strands, pieces)], pieces };
  const islands = parted.map((island) => {
    const members = strands.filter((_, index) => island.includes(index));
    return merged(members, reachedFrom(members, pieces));
  });
  return { islands, pieces };
}

/** The new wires that touch these strands, also over other new ones. */
function reachedFrom(strands: Strand[], pieces: Strand["pieces"]): Strand["pieces"] {
  const keys = ({ x, y }: { x: number; y: number }) => `${x},${y}`;
  const reached = new Set(strands.flatMap(({ pins, pieces: own }) => [...pins, ...own.flatMap(pointsOn)]).map(keys));
  const found = new Set<Strand["pieces"][number]>();
  for (let before = -1; before !== found.size; ) {
    before = found.size;
    for (const piece of pieces) {
      const points = pointsOn(piece).map(keys);
      if (found.has(piece) || !points.some((point) => reached.has(point))) continue;
      found.add(piece);
      for (const point of points) reached.add(point);
    }
  }
  return [...found];
}
