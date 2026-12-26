/** Makes a drawing out of clusters that have their places. */

import type { SchematicComponent, SchematicDocument, SchematicWire } from "../../contracts";
import { SCHEMATIC_VERSION } from "../../contracts";
import { add } from "../model/geometry";
import { type Piece, tidyWires } from "../model/wires";
import { type Cluster, componentAt } from "./cluster";
import type { Plan } from "./plan";
import type { Spot } from "./place";
import type { Tag } from "./tags";

export function compose(plan: Plan, clusters: Cluster[]): SchematicDocument {
  const { parts, title, directives, probes } = plan;
  const placed = clusters.flatMap(({ items, spots }) =>
    items.map(({ part }, index) => [part, spots[index] as Spot] as const),
  );
  const spots = new Map(placed);
  const components: SchematicComponent[] = parts.flatMap((part) => {
    const spot = spots.get(part);
    return spot ? [componentAt(part, spot)] : [];
  });
  const pieces: Piece[] = [];
  for (const { pose, x, y } of spots.values()) {
    for (const { kind, name, at, rotation, stub } of pose.marks) {
      components.push(plain(kind, name, add(at, { x, y }), rotation));
      const corners = stub.map((point) => add(point, { x, y }));
      corners.slice(1).forEach((to, index) => pieces.push({ from: corners[index] ?? to, to }));
    }
  }
  const tags = clusters.flatMap((cluster) => cluster.tags);
  pieces.push(...clusters.flatMap((cluster) => cluster.pieces), ...tags.flatMap(({ stub }) => stub));
  // Probes show their signals in the order of the drawing.
  const shown = probes.flatMap((probe) => tags.filter((tag) => tag.probe === probe));
  for (const tag of [...tags.filter(({ probe }) => !probe), ...shown]) components.push(ofTag(tag));
  return {
    ...{ version: SCHEMATIC_VERSION, title, directives },
    components: components.map((component, index) => ({ ...component, id: `c${index + 1}` })),
    wires: joined(pieces),
  };
}

export const plain = (
  kind: SchematicComponent["kind"],
  name: string,
  at: SchematicComponent["at"],
  rotation: SchematicComponent["rotation"],
  mirrored = false,
): SchematicComponent => ({ id: "", kind, name, at, rotation, mirrored, values: {} });

export const ofTag = ({ kind, name, at, rotation, mirrored }: Tag): SchematicComponent =>
  plain(kind, kind.endsWith("probe") ? "" : name, at, rotation, mirrored);

const joined = (pieces: Piece[]): SchematicWire[] =>
  tidyWires(pieces.map((piece) => ({ id: "", ...piece }))).map((wire, index) => ({
    ...wire,
    id: `w${index + 1}`,
  }));
