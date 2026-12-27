/** The parts bin: every component, ready to be taken by a click or a drag. */

import type { ComponentKind, SchematicComponent } from "../../contracts";
import { h, svg } from "../../dom";
import { CATALOGUE } from "../model/catalogue";
import { newComponent } from "../model/edit";
import { bodyOf, pinsOf } from "../model/geometry";
import { drawComponent, drawSymbol } from "./parts";
import { icon } from "./icons";
import { rove } from "./roving";
import { symbolOf, UNIT } from "./symbols";

/** Keys that take a part, by the kind of the part. */
export const PART_KEYS: Partial<Record<ComponentKind, string>> = {
  ground: "G",
  label: "N",
  "voltage-probe": "P",
  "current-probe": "I",
  resistor: "1",
  capacitor: "2",
  inductor: "3",
  "voltage-source": "4",
  diode: "5",
  npn: "6",
  nmos: "7",
  njf: "8",
  opamp: "9",
  block: "0",
};

/** Pixels that a pointer moves before a press becomes a drag. */
const STILL = 6;

export interface BinActions {
  take(kind: ComponentKind): void;
  /** The pointer moves over the page with a part. */
  carry(event: PointerEvent): void;
  /** It was released there. */
  release(event: PointerEvent): void;
}

const GROUPS = [
  ["wiring", "Wiring"],
  ["passive", "Passive"],
  ["sources", "Sources"],
  ["semiconductors", "Semiconductors"],
  ["amplifiers", "Amplifiers"],
  ["logic", "Logic"],
  ["blocks", "Other elements"],
] as const;

export function createBin(actions: BinActions): HTMLElement {
  // Whoever has a part needs the sheet, which the open bin covers.
  const own: BinActions = {
    ...actions,
    take: (kind) => {
      actions.take(kind);
      all.show(false);
    },
  };
  const groups = GROUPS.map(([group, title]) => {
    const parts = CATALOGUE.filter((definition) => definition.group === group);
    const buttons = parts.map(({ kind, title }) => createPart(kind, title, own));
    return h("div", { class: "sch-bin-group", role: "group", "aria-label": title }, ...buttons);
  });
  const bin = h("div", { class: "sch-bin", role: "toolbar", "aria-label": "Parts" }, ...groups);
  rove(bin);
  const all = withAll(bin);
  return all.element;
}

/** A small window shows one row of the bin, and a button for all of it. */
function withAll(bin: HTMLElement): { element: HTMLElement; show(open: boolean): void } {
  bin.id = `sch-bin-${++bins}`;
  const all = h("button", {
    ...{ class: "sch-tool sch-bin-all", type: "button", "aria-label": "All parts", title: "All parts" },
    ...{ "aria-expanded": "false", "aria-controls": bin.id },
  });
  all.append(icon("all"));
  const element = h("div", { class: "sch-parts" }, bin, all);
  const show = (open: boolean) => {
    element.classList.toggle("open", open);
    all.setAttribute("aria-expanded", String(open));
  };
  all.addEventListener("click", () => show(!element.classList.contains("open")));
  element.addEventListener("keydown", (event) => {
    if (event.key !== "Escape" || !element.classList.contains("open")) return;
    event.stopPropagation();
    show(false);
    all.focus();
  });
  return { element, show };
}

let bins = 0;

function createPart(kind: ComponentKind, title: string, actions: BinActions): HTMLElement {
  const key = PART_KEYS[kind];
  const button = h("button", {
    class: "sch-part-button",
    type: "button",
    "aria-label": title,
    title: key ? `${title} (${key})` : title,
    "data-kind": kind,
  });
  button.append(picture(kind));
  let start: PointerEvent | null = null;
  let dragged = false;
  button.addEventListener("pointerdown", (event) => {
    if (event.button !== 0) return;
    start = event;
    dragged = false;
    button.setPointerCapture(event.pointerId);
  });
  button.addEventListener("pointermove", (event) => {
    if (!start) return;
    const { clientX, clientY } = start;
    const far = Math.hypot(event.clientX - clientX, event.clientY - clientY) >= STILL;
    if (!dragged && !far) return;
    if (!dragged && movesBin(event, start)) return;
    if (!dragged) actions.take(kind);
    dragged = true;
    actions.carry(event);
  });
  button.addEventListener("pointerup", (event) => {
    if (dragged) actions.release(event);
    start = null;
  });
  button.addEventListener("pointercancel", () => {
    start = null;
  });
  button.addEventListener("click", () => {
    // A drag ends with a click as well.
    if (!dragged) actions.take(kind);
    dragged = false;
  });
  return button;
}

/** Whether a finger moves the row of parts sideways, instead of taking one out of it. */
function movesBin({ pointerType, clientX, clientY, target }: PointerEvent, start: PointerEvent): boolean {
  const bin = target instanceof Element ? target.closest(".sch-bin") : null;
  const isRow = bin !== null && bin.scrollWidth > bin.clientWidth;
  return pointerType === "touch" && isRow && Math.abs(clientX - start.clientX) > Math.abs(clientY - start.clientY);
}

/** What the picture of a part shows, where that is not its whole symbol. */
const VIEWS: Partial<Record<ComponentKind, string>> = {
  label: "-2 -11 26 22",
  "current-probe": "-7 -16 23 23",
  transformer: "2 2 36 36",
  opamp: "5 -14 42 48",
  module: "-1 -13 46 36",
};

/** Two long leads would make the symbol between them small. */
const LEAD = 6;

function viewOf(component: SchematicComponent): string {
  const { left, top, right, bottom } = bodyOf(component);
  const pins = pinsOf(component);
  const lead = pins.length === 2 || component.kind === "potentiometer" ? LEAD : -2;
  const isUpright = component.rotation === 90;
  const [x, y] = isUpright ? [-2, lead] : [lead, -2];
  const width = (right - left) * UNIT - 2 * x;
  const height = (bottom - top) * UNIT - 2 * y;
  return `${left * UNIT + x} ${top * UNIT + y} ${width} ${height}`;
}

function drawingFor(component: SchematicComponent): SVGElement {
  const { kind } = component;
  if (kind === "label") return drawComponent(component);
  if (kind === "module") return svg("path", { class: "sch-lines", d: symbolOf(kind).lines });
  return drawSymbol(component);
}

function picture(kind: ComponentKind): SVGSVGElement {
  const component: SchematicComponent = { ...newComponent(kind), name: "a" };
  const drawn = drawingFor(component);
  // Too small to read, and not the name of the button.
  for (const name of drawn.querySelectorAll(".sch-pin")) name.remove();
  const viewBox = VIEWS[kind] ?? viewOf(component);
  return svg("svg", { viewBox, class: `sch-picture ${kind}`, "aria-hidden": "true" }, drawn);
}
