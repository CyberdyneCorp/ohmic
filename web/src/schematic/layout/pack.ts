/** Puts clusters side by side: supplies at the left, then the others in rows. */

import type { GridPoint } from "../../contracts";
import { add, joinBoxes } from "../model/geometry";
import type { Piece } from "../model/wires";
import { boxesOf, type Cluster } from "./cluster";
import type { Nets } from "./nets";

const GAP = 3;
/** Width of a sheet compared with its height. */
const ASPECT = 1.7;
/** Where the drawing starts. */
const CORNER = 2;

interface Sized {
  cluster: Cluster;
  left: number;
  bottom: number;
  width: number;
  height: number;
}

function sized(cluster: Cluster): Sized {
  const { left, right, top, bottom } = joinBoxes(boxesOf(cluster));
  return { cluster, left, bottom, width: right - left, height: bottom - top };
}

export function packed(clusters: Cluster[], nets: Nets): Cluster[] {
  const isSupply = ({ items }: Cluster) => items.every(({ part }) => nets.supplies.has(part));
  const area = ({ width, height }: Sized) => width * height;
  const others = clusters.filter((one) => !isSupply(one)).map(sized);
  // Large ones first, but those of a similar size stay in the order of the netlist.
  const size = (one: Sized) => Math.round(Math.log2(area(one) + 1) / 2);
  const all = [...clusters.filter(isSupply).map(sized), ...others.sort((a, b) => size(b) - size(a))];
  const total = all.reduce((sum, { width, height }) => sum + (width + GAP) * (height + GAP), 0);
  const widest = Math.max(0, ...others.map(({ width }) => width));
  const supplies = all.slice(0, all.length - others.length);
  const start = supplies.reduce((sum, { width }) => sum + width + GAP, 0);
  const limit = Math.max(Math.sqrt(total * ASPECT), widest + Math.min(start, 40));
  const result: Cluster[] = [];
  let top = CORNER;
  for (const row of rowsOf(all, limit)) {
    const height = Math.max(...row.map((one) => one.height));
    let x = CORNER;
    for (const one of row) {
      const by = { x: Math.ceil(x - one.left), y: Math.ceil(top + height - one.bottom) };
      result.push(moved(one.cluster, by));
      x += Math.ceil(one.width) + GAP;
    }
    top += Math.ceil(height) + GAP;
  }
  return result;
}

function rowsOf(all: Sized[], limit: number): Sized[][] {
  const rows: Sized[][] = [];
  let width = Number.POSITIVE_INFINITY;
  for (const one of all) {
    if (width + one.width > limit) {
      rows.push([]);
      width = 0;
    }
    rows.at(-1)?.push(one);
    width += one.width + GAP;
  }
  return rows;
}

const movedPiece = ({ from, to }: Piece, by: GridPoint): Piece => ({ from: add(from, by), to: add(to, by) });

function moved(cluster: Cluster, by: GridPoint): Cluster {
  return {
    ...cluster,
    spots: cluster.spots.map(({ pose, x, y }) => ({ pose, x: x + by.x, y: y + by.y })),
    pieces: cluster.pieces.map((piece) => movedPiece(piece, by)),
    tags: cluster.tags.map((tag) => ({
      ...tag,
      at: add(tag.at, by),
      stub: tag.stub.map((piece) => movedPiece(piece, by)),
    })),
  };
}
