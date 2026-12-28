/**
 * What somebody is doing with a drawing: the tool in hand, the selection, and
 * every command. It knows nothing about pointers, keys or the page.
 */

import type { ComponentKind, GridPoint, SchematicComponent, SchematicDocument, SchematicSlider } from "../contracts";
import { Emitter } from "../emitter";
import { definitionOf } from "./model/catalogue";
import {
  addWire,
  change,
  type Fragment,
  insert,
  mirrorFragment,
  newComponent,
  pick,
  pivotOf,
  remove,
  turnFragment,
  update,
  withValue,
} from "./model/edit";
import { haveSameNets } from "./model/connectivity";
import { centreOf, samePoint, snap, subtract } from "./model/geometry";
import { History } from "./model/history";
import { isConnectable, pinToClamp, pointToTouch } from "./model/hit";
import { moveItems } from "./model/move";
import { probedSignals, readCircuit } from "./model/netlist";
import { changeSlider, including, MOST_SLIDERS, setSlid, toggleSlider } from "./model/sliders";
import { elbow, type Piece } from "./model/wires";

export type Tool =
  | { kind: "select" }
  | { kind: "area" }
  | { kind: "wire"; from: GridPoint | null; first: "x" | "y" | null; done: Piece[] }
  | { kind: "place"; fragment: Fragment };

export interface SessionEvents {
  /** The drawing changed by a command. */
  edit: undefined;
  /** Something else changed: selection, tool, or what follows the pointer. */
  view: undefined;
  /** For somebody who cannot see the drawing. */
  announce: string;
  probe: string;
  slid: undefined;
}

const NOTHING: Fragment = { components: [], wires: [] };

export class Session {
  readonly events = new Emitter<SessionEvents>();
  #history: History<SchematicDocument>;
  #selection: ReadonlySet<string> = new Set();
  #tool: Tool = { kind: "select" };
  #clipboard: Fragment = NOTHING;
  /** The drawing while something is dragged. */
  #preview: SchematicDocument | null = null;
  /** Where the pointer or the keyboard is, on the grid. */
  #cursor: GridPoint = { x: 0, y: 0 };
  #isSliding = false;

  constructor(document: SchematicDocument) {
    this.#history = new History(document);
  }

  get document(): SchematicDocument {
    return this.#history.present;
  }

  /** The drawing as it looks now, also in the middle of a drag. */
  get visible(): SchematicDocument {
    return this.#preview ?? this.document;
  }

  /** Whether dropping what is dragged would connect or part something. */
  get rewires(): boolean {
    return this.#preview !== null && !haveSameNets(this.document, this.#preview);
  }

  get selection(): ReadonlySet<string> {
    return this.#selection;
  }

  get tool(): Tool {
    return this.#tool;
  }

  get cursor(): GridPoint {
    return this.#cursor;
  }

  get canUndo(): boolean {
    return this.#history.canUndo;
  }

  get canRedo(): boolean {
    return this.#history.canRedo;
  }

  get canPaste(): boolean {
    return this.#clipboard.components.length + this.#clipboard.wires.length > 0;
  }

  /** The only selected component, or `null`. */
  get selected(): SchematicComponent | null {
    if (this.#selection.size !== 1) return null;
    return this.document.components.find(({ id }) => this.#selection.has(id)) ?? null;
  }

  /** Starts over with another drawing. */
  open(document: SchematicDocument): void {
    this.#history = new History(document);
    this.#preview = null;
    this.#selection = new Set();
    this.#tool = { kind: "select" };
    this.#view();
  }

  edit(document: SchematicDocument, topic: string | null = null): void {
    this.#preview = null;
    if (document === this.document) return this.#view();
    this.#history.push(document, topic);
    this.#edited();
  }

  undo(): void {
    this.#travel(() => this.#history.undo());
  }

  redo(): void {
    this.#travel(() => this.#history.redo());
  }

  #travel(step: () => void): void {
    this.setTool({ kind: "select" });
    const before = this.document;
    step();
    if (this.document !== before) this.#edited();
  }

  #edited(): void {
    const { components, wires } = this.document;
    const ids = new Set([...components, ...wires].map(({ id }) => id));
    this.#selection = new Set([...this.#selection].filter((id) => ids.has(id)));
    this.events.emit("edit", undefined);
    this.#view();
  }

  #view(): void {
    this.events.emit("view", undefined);
  }

  // Selecting

  select(ids: Iterable<string>): void {
    this.#selection = new Set(ids);
    const { selected } = this;
    if (selected) this.events.emit("announce", describe(selected));
    this.#view();
  }

  /** Selects a component and goes there. */
  show(id: string): void {
    const component = this.document.components.find((one) => one.id === id);
    if (!component) return;
    this.setTool({ kind: "select" });
    this.#cursor = centreOf(component);
    this.select([id]);
  }

  toggle(id: string): void {
    const next = new Set(this.#selection);
    if (!next.delete(id)) next.add(id);
    this.select(next);
  }

  selectAll(): void {
    this.select([...this.document.components, ...this.document.wires].map(({ id }) => id));
  }

  /** Selects the next component in the order of the document. */
  step(by: 1 | -1): void {
    const { components } = this.document;
    if (components.length === 0) return;
    const index = components.findIndex(({ id }) => this.#selection.has(id));
    const from = index < 0 && by < 0 ? 0 : index;
    const next = components[(from + by + components.length) % components.length];
    if (!next) return;
    this.show(next.id);
  }

  // Tools

  setTool(tool: Tool): void {
    this.#tool = tool;
    this.#preview = null;
    this.#view();
  }

  /** Takes a new component into the hand. */
  take(kind: ComponentKind): void {
    this.hold({ components: [newComponent(kind)], wires: [] });
    this.events.emit("announce", `${definitionOf(kind).title}: choose its place`);
  }

  /** Takes parts into the hand, with their middle at the pointer. */
  hold(fragment: Fragment): void {
    if (fragment.components.length + fragment.wires.length === 0) return;
    this.#selection = new Set();
    this.setTool({ kind: "place", fragment });
  }

  cancel(): void {
    if (this.#tool.kind !== "select" || this.#preview) return this.setTool({ kind: "select" });
    this.select([]);
  }

  /** `point` need not be on the grid. */
  pointAt(point: GridPoint): void {
    const at = snap(this.#attracted(point));
    if (samePoint(at, this.#cursor)) return;
    this.#cursor = at;
    if (this.#tool.kind === "wire" && this.#tool.from && !this.#tool.first) {
      const { from } = this.#tool;
      const first = Math.abs(at.x - from.x) >= Math.abs(at.y - from.y) ? "x" : "y";
      this.#tool = { ...this.#tool, first };
    }
    this.#view();
  }

  /** Probes jump to what they can measure. */
  #attracted(point: GridPoint): GridPoint {
    if (this.#tool.kind !== "place") return point;
    const [only, ...others] = this.#tool.fragment.components;
    if (!only || others.length > 0) return point;
    if (only.kind === "current-probe") return pinToClamp(this.document, point)?.at ?? point;
    return only.kind === "voltage-probe" ? pointToTouch(this.document, point) : point;
  }

  /** What is in the hand, at the place where it would go. */
  get ghost(): Fragment | null {
    if (this.#tool.kind !== "place") return null;
    const { fragment } = this.#tool;
    const by = subtract(this.#cursor, pivotOf(fragment));
    return insert({ ...this.document, components: [], wires: [] }, fragment, by).document;
  }

  /** Puts down what is in the hand. */
  place({ again = false } = {}): void {
    if (this.#tool.kind !== "place") return;
    const { fragment } = this.#tool;
    const by = subtract(this.#cursor, pivotOf(fragment));
    const { document, ids } = insert(this.document, fragment, by);
    if (!again) this.#tool = { kind: "select" };
    this.edit(document);
    this.select(again ? [] : ids);
    this.#showProbes(document.components.filter(({ id }) => ids.has(id)));
  }

  #showProbes(components: SchematicComponent[]): void {
    const circuit = readCircuit(this.document);
    const probes = components.filter(({ kind }) => kind.endsWith("probe"));
    const signals = probedSignals({
      ...circuit,
      document: { ...this.document, components: probes },
    });
    for (const signal of signals) this.events.emit("probe", signal);
  }

  // Wires

  startWire(from: GridPoint): void {
    this.#cursor = from;
    this.setTool({ kind: "wire", from, first: null, done: [] });
  }

  /** The wire that is being drawn, up to the pointer. */
  get wire(): Piece[] {
    if (this.#tool.kind !== "wire" || !this.#tool.from) return [];
    const { from, first, done } = this.#tool;
    return [...done, ...elbow(from, this.#cursor, first ?? "x")];
  }

  /** Fixes the wire up to the pointer, and ends it where it meets something. */
  fixWire({ end = false } = {}): void {
    if (this.#tool.kind !== "wire") return;
    if (!this.#tool.from) return this.startWire(this.#cursor);
    const { from } = this.#tool;
    const pieces = this.wire;
    if (end || samePoint(from, this.#cursor) || isConnectable(this.document, this.#cursor)) {
      this.#tool = { kind: "select" };
      return this.edit(pieces.length > 0 ? addWire(this.document, pieces) : this.document);
    }
    this.setTool({ kind: "wire", from: this.#cursor, first: null, done: pieces });
  }

  // Changes of the selection

  /** Shows the selection moved, until `edit` or `cancel`. */
  drag(by: GridPoint): void {
    this.#preview = moveItems(this.document, this.#selection, by);
    this.#view();
  }

  /** Ends a drag and keeps it. */
  drop(): void {
    if (this.#preview) this.edit(this.#preview);
  }

  nudge(by: GridPoint): void {
    this.edit(moveItems(this.document, this.#selection, by), "nudge");
  }

  turn(): void {
    this.#transform(turnFragment);
  }

  mirror(): void {
    this.#transform(mirrorFragment);
  }

  #transform(by: (fragment: Fragment) => Fragment): void {
    if (this.#tool.kind === "place") {
      return this.setTool({ kind: "place", fragment: by(this.#tool.fragment) });
    }
    this.edit(change(this.document, this.#selection, by));
  }

  delete(): void {
    if (this.#selection.size > 0) this.edit(remove(this.document, this.#selection));
  }

  copy(): Fragment {
    const fragment = pick(this.document, this.#selection);
    if (fragment.components.length + fragment.wires.length > 0) {
      this.#clipboard = fragment;
      this.events.emit("announce", "Copied");
      this.#view();
    }
    return fragment;
  }

  paste(fragment = this.#clipboard): void {
    this.hold(fragment);
  }

  setName(id: string, name: string): void {
    this.edit(update(this.document, id, { name }), `name ${id}`);
  }

  setValue(id: string, key: string, value: string): void {
    this.edit(withValue(this.document, id, key, value), `value ${id} ${key}`);
  }

  /** Opens a file of Verilog in a block. */
  setSource(id: string, file: string, text: string): void {
    const name = file.replace(/[^\w.-]/g, "_").replace(/(\.\w+)?$/, (ending) => (/^\.sv$/i.test(ending) ? ".sv" : ".v"));
    const named = update(this.document, id, { values: { file: name } });
    this.edit(withValue(named, id, "source", text), `source ${id}`);
  }

  // Sliders

  /** Whether the drawing changes because a slider is moving. */
  get isSliding(): boolean {
    return this.#isSliding;
  }

  /** Moves a value by its slider. All of one `gesture` is one step of undo. */
  slide(slider: SchematicSlider, text: string, gesture: number): void {
    this.#isSliding = true;
    this.edit(setSlid(this.document, slider, text), `slide ${slider.component} ${slider.key} ${gesture}`);
    this.#isSliding = false;
  }

  /** The slider was let go. */
  letGo(): void {
    this.events.emit("slid", undefined);
  }

  toggleSlider(component: string | null, key: string): void {
    const document = toggleSlider(this.document, { component, key });
    if (document === this.document) return this.events.emit("announce", `There is room for ${MOST_SLIDERS} sliders`);
    this.edit(document);
  }

  changeSlider(slider: SchematicSlider): void {
    this.edit(changeSlider(this.document, slider));
  }

  /** Writes an exact value, and makes the range larger if it lies outside. */
  typeSlid(slider: SchematicSlider, text: string, value: number): void {
    const changed = changeSlider(this.document, including(slider, value));
    this.edit(setSlid(changed, slider, text));
  }

  setText(key: "title" | "directives", value: string): void {
    this.edit({ ...this.document, [key]: value }, key);
  }
}

function describe({ kind, name, values }: SchematicComponent): string {
  const { title, parameters } = definitionOf(kind);
  const value = values[parameters[0]?.key ?? ""] ?? "";
  return `${title} ${name} ${value}`.trim();
}
