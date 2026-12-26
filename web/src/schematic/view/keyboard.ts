/** Keys on the sheet. Everything that the mouse can do has a key. */

import type { ComponentKind, GridPoint } from "../../contracts";
import type { Session } from "../session";
import { PART_KEYS } from "./bin";

export interface KeyActions {
  run(): void;
  help(): void;
  /** Shows or hides the moving charges. */
  toggleCurrents(): void;
  fit(): void;
  zoom(factor: number): void;
  editValues(): void;
  /** Clicks at the cursor. */
  click(): void;
  /** The cursor was moved with the arrows. */
  moved(): void;
  holdSpace(held: boolean): void;
}

const ARROWS: Record<string, GridPoint> = {
  ArrowLeft: { x: -1, y: 0 },
  ArrowRight: { x: 1, y: 0 },
  ArrowUp: { x: 0, y: -1 },
  ArrowDown: { x: 0, y: 1 },
};

const PARTS = new Map(
  Object.entries(PART_KEYS).map(([kind, key]) => [key.toLowerCase(), kind as ComponentKind]),
);

type Action = () => void;

export function listenToKeys(element: HTMLElement, session: Session, actions: KeyActions): void {
  const plain: Record<string, Action> = {
    w: () => session.setTool({ kind: "wire", from: null, first: null, done: [] }),
    s: () => session.setTool({ kind: "area" }),
    r: () => session.turn(),
    m: () => session.mirror(),
    f: actions.fit,
    c: actions.toggleCurrents,
    "+": () => actions.zoom(1.25),
    "=": () => actions.zoom(1.25),
    "-": () => actions.zoom(0.8),
    "?": actions.help,
    ".": () => session.step(1),
    ",": () => session.step(-1),
    escape: () => session.cancel(),
    delete: () => session.delete(),
    backspace: () => session.delete(),
    enter: () => {
      if (session.tool.kind === "select" && session.selected) actions.editValues();
      else actions.click();
    },
    " ": () => actions.holdSpace(true),
  };
  const withControl: Record<string, Action> = {
    z: () => session.undo(),
    y: () => session.redo(),
    a: () => session.selectAll(),
    d: () => {
      session.copy();
      session.paste();
    },
    enter: actions.run,
  };

  const arrow = (key: string, far: boolean): Action | undefined => {
    const step = ARROWS[key];
    if (!step) return undefined;
    const by = far ? { x: step.x * 5, y: step.y * 5 } : step;
    return () => {
      if (session.tool.kind === "select" && session.selection.size > 0) return session.nudge(by);
      const { x, y } = session.cursor;
      session.pointAt({ x: x + by.x, y: y + by.y });
      actions.moved();
    };
  };

  const find = (event: KeyboardEvent): Action | undefined => {
    const key = event.key.toLowerCase();
    if (event.altKey) return undefined;
    if (event.ctrlKey || event.metaKey) {
      return key === "z" && event.shiftKey ? () => session.redo() : withControl[key];
    }
    const kind = PARTS.get(key);
    if (kind) return () => session.take(kind);
    return arrow(event.key, event.shiftKey) ?? plain[key];
  };

  element.addEventListener("keydown", (event) => {
    const action = find(event);
    if (!action) return;
    event.preventDefault();
    action();
  });
  element.addEventListener("keyup", (event) => {
    if (event.key === " ") actions.holdSpace(false);
  });
  element.addEventListener("blur", () => actions.holdSpace(false));
}
