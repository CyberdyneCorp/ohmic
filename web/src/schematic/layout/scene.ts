/** What lies where in a drawing that is being changed. */

import type { GridPoint, SchematicComponent, SchematicDocument } from "../../contracts";
import { SCHEMATIC_VERSION } from "../../contracts";
import { add, type Box, bodyOf, keyOf, pinsOf } from "../model/geometry";
import { readCircuit } from "../model/netlist";
import type { Piece } from "../model/wires";
import { arrange } from "../view/arrange";
import { boxOfWords, flagBox } from "../view/labels";
import { boxesOfProbe } from "../view/probes";
import { componentAt } from "./cluster";
import { plain } from "./compose";
import type { NodePoint } from "./items";
import type { Kept } from "./keep";
import type { Nets } from "./nets";
import { boxesAt, type Spot } from "./place";
import { type Part, type Plan, probedPins } from "./plan";
import type { Terminal } from "./route";
import { type Strand } from "./tags";

/** A strand, and whether a label or ground symbol says which node it is. */
export type Marked = Strand & { isMarked: boolean };

export class Scene {
  readonly nets: Nets;
  readonly hard: Box[] = [];
  readonly soft: Box[] = [];
  readonly points: NodePoint[] = [];
  readonly terminals: Terminal[] = [];
  /** Ground symbols, labels and probes. */
  readonly marks: SchematicComponent[];
  readonly pieces: Piece[];
  readonly strands: Marked[];

  constructor(plan: Plan, kept: Kept, nets: Nets) {
    const { parts } = plan;
    this.nets = nets;
    this.marks = [...kept.others];
    this.pieces = kept.strands.flatMap(({ wires }) => wires);
    this.strands = kept.strands.map(({ name, wires, pins, isMarked }) => ({
      ...{ node: nets.idOf(name), name, pins, isMarked },
      pieces: wires,
    }));
    this.#takeRoom(kept);
    const alone = new Set(
      parts.flatMap((part, index) => {
        const old = kept.parts[index];
        const probed = probedPins(plan, part);
        const pins = old ? pinsOf(old).filter(({ pin }) => probed.includes(pin)) : [];
        return pins.map(({ at }) => keyOf(at));
      }),
    );
    for (const { node, pins, pieces } of this.strands) {
      const places = [...pins, ...pieces.flatMap(({ from, to }) => [from, to])];
      this.points.push(...places.map((at) => ({ ...at, node, isAlone: alone.has(keyOf(at)) })));
    }
    // Pins whose wires did not stay are strands of their own.
    const known = new Set(this.strands.flatMap(({ pins }) => pins.map(keyOf)));
    parts.forEach(({ nodes }, index) => {
      const part = kept.parts[index];
      for (const { pin, at } of part ? pinsOf(part) : []) {
        if (known.has(keyOf(at))) continue;
        known.add(keyOf(at));
        this.#addPin(nodes[pin] ?? "", at, false);
      }
    });
  }

  #takeRoom({ parts, strands, others }: Kept): void {
    const own = parts.flatMap((part) => part ?? []);
    const document: SchematicDocument = {
      ...{ version: SCHEMATIC_VERSION, title: "", directives: "" },
      components: [...own, ...others],
      wires: strands.flatMap(({ wires }) => wires),
    };
    const { words } = arrange(readCircuit(document), new Map(), () => "");
    this.hard.push(...own.map(bodyOf), ...others.flatMap(roomOf));
    this.soft.push(...[...words.values()].flat().map(boxOfWords));
  }

  #addPin(name: string, at: GridPoint, isMarked: boolean): void {
    const node = this.nets.idOf(name);
    this.points.push({ ...at, node });
    this.strands.push({ node, name, isMarked, pieces: [], pins: [at] });
  }

  /** Puts a new part down, with the marks at its pins. */
  add(part: Part, spot: Spot): SchematicComponent {
    const { pose, x, y } = spot;
    this.hard.push(...boxesAt(spot, pose.hard));
    this.soft.push(...boxesAt(spot, pose.soft));
    for (const { kind, name, at, rotation, stub } of pose.marks) {
      const place = add(at, { x, y });
      this.marks.push(plain(kind, name, place, rotation));
      const corners = stub.map((point) => add(point, { x, y }));
      corners.slice(1).forEach((to, index) => this.pieces.push({ from: corners[index] ?? to, to }));
      const node = this.nets.idOf(name);
      this.points.push(...[...corners, place].map((point) => ({ ...point, node })));
    }
    this.terminals.push(...pose.pins.map((pin) => ({ ...pin, x: x + pin.x, y: y + pin.y })));
    const component = componentAt(part, spot);
    for (const { pin, at } of pinsOf(component)) {
      const name = part.nodes[pin] ?? "";
      this.#addPin(name, at, this.nets.isRail(name));
    }
    return component;
  }
}

function roomOf(mark: SchematicComponent): Box[] {
  if (mark.kind === "label") return [flagBox(mark)];
  return mark.kind.endsWith("probe") ? boxesOfProbe(mark, "v(out)") : [bodyOf(mark)];
}
