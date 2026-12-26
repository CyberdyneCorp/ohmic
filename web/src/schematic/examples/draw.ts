/** A short way to write drawings down. */

import type {
  ComponentKind,
  Rotation,
  SchematicComponent,
  SchematicDocument,
} from "../../contracts";
import { SCHEMATIC_VERSION } from "../../contracts";
import { definitionOf, initialValues } from "../model/catalogue";
import { addPieces, type Piece } from "../model/wires";

export interface Example {
  /** Stays the same, for links. */
  id: string;
  /** What there is to see, in one sentence. */
  about: string;
  document: SchematicDocument;
}

interface Turn {
  rotation?: Rotation;
  mirrored?: boolean;
}

type Part = Omit<SchematicComponent, "id">;

export function part(
  kind: ComponentKind,
  name: string,
  x: number,
  y: number,
  values: Record<string, string> = {},
  { rotation = definitionOf(kind).rotation, mirrored = false }: Turn = {},
): Part {
  const all = { ...initialValues(kind), ...values };
  return { kind, name, at: { x, y }, rotation, mirrored, values: all };
}

export const ground = (x: number, y: number): Part => part("ground", "0", x, y);
export const label = (name: string, x: number, y: number, rotation: Rotation = 0): Part =>
  part("label", name, x, y, {}, { rotation });
/** Probes point up and to the right, or to the left. */
export const voltage = (x: number, y: number, side: "right" | "left" = "right"): Part =>
  part("voltage-probe", "", x, y, {}, { mirrored: side === "left" });
export const current = (x: number, y: number, side: "right" | "left" = "right"): Part =>
  part("current-probe", "", x, y, {}, { mirrored: side === "left" });

/** Upright, with the first pin at the top. */
export const DOWN: Turn = { rotation: 90 };
/** Upright, with the first pin at the bottom. */
export const UP: Turn = { rotation: 270 };

/** Each line lists the corners of a wire: x, y, x, y and so on. */
export function draw(
  id: string,
  title: string,
  about: string,
  directives: string[],
  parts: Part[],
  lines: number[][],
): Example {
  const document: SchematicDocument = {
    version: SCHEMATIC_VERSION,
    title,
    components: parts.map((component, index) => ({ id: `c${index + 1}`, ...component })),
    wires: addPieces([], lines.flatMap(piecesOf)),
    directives: directives.join("\n"),
  };
  return { id, about, document };
}

function piecesOf(line: number[]): Piece[] {
  const pieces: Piece[] = [];
  for (let index = 0; index + 3 < line.length; index += 2) {
    const [x = 0, y = 0, x2 = 0, y2 = 0] = line.slice(index, index + 4);
    pieces.push({ from: { x, y }, to: { x: x2, y: y2 } });
  }
  return pieces;
}
