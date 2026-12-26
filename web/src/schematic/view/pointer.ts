/**
 * Mouse, pen and fingers on the sheet. One finger works like the mouse, but
 * moves the sheet where nothing is; two fingers always move and zoom it.
 */

import type { GridPoint } from "../../contracts";
import { within } from "../model/edit";
import { type Box, boxAround, isHorizontal, subtract } from "../model/geometry";
import { hitTest } from "../model/hit";
import type { Session } from "../session";
import type { Canvas } from "./canvas";

/** Pixels that a pointer may move and still only click. */
const STILL = 5;
/** Pixels that a pointer may miss something. */
const REACH = { mouse: 7, touch: 15 };

/** What the pointer does until it is released. */
interface Gesture {
  start: PointerEvent;
  moved: boolean;
  move(event: PointerEvent): void;
  end(event: PointerEvent): void;
}

type Handlers = Pick<Gesture, "move" | "end">;

export class PointerInput {
  readonly #canvas: Canvas;
  readonly #session: Session;
  readonly #activate: () => void;
  readonly #fingers = new Map<number, GridPoint>();
  #gesture: Gesture | null = null;
  #spaceHeld = false;
  /** The frame of a box selection, and whether the pointer is on the sheet. */
  box: Box | null = null;
  isOver = false;

  /** `activate` is called for a double click on a part. */
  constructor(canvas: Canvas, session: Session, activate: () => void) {
    this.#canvas = canvas;
    this.#session = session;
    this.#activate = activate;
    const { element } = canvas;
    element.addEventListener("pointerdown", (event) => this.#down(event));
    element.addEventListener("pointermove", (event) => this.#move(event));
    element.addEventListener("pointerup", (event) => this.#up(event));
    element.addEventListener("pointercancel", (event) => this.#cancel(event));
    element.addEventListener("pointerleave", () => this.#leave());
    element.addEventListener("wheel", (event) => this.#wheel(event), { passive: false });
    element.addEventListener("contextmenu", (event) => event.preventDefault());
    element.addEventListener("dblclick", () => this.#doubleClick());
  }

  /** While the space bar is held, dragging moves the sheet. */
  holdSpace(held: boolean): void {
    this.#spaceHeld = held;
  }

  #reach({ pointerType }: PointerEvent): number {
    const pixels = pointerType === "touch" ? REACH.touch : REACH.mouse;
    return Math.min(pixels / this.#canvas.viewport.scale, 1.2);
  }

  #down(event: PointerEvent): void {
    this.#canvas.element.focus({ preventScroll: true });
    this.#canvas.element.setPointerCapture(event.pointerId);
    if (event.pointerType === "touch") {
      this.#fingers.set(event.pointerId, this.#canvas.offset(event));
      if (this.#fingers.size > 1) return this.#abandon();
    }
    this.#begin(event);
  }

  #begin(event: PointerEvent): void {
    this.isOver = true;
    const handlers = this.#choose(event);
    this.#gesture = { start: event, moved: false, ...handlers };
  }

  #choose(event: PointerEvent): Handlers {
    const point = this.#canvas.locate(event);
    const session = this.#session;
    if (event.button !== 0 || this.#spaceHeld) return this.#panning(event);
    switch (session.tool.kind) {
      case "place":
        session.pointAt(point);
        return this.#placing();
      case "wire":
        session.pointAt(point);
        if (session.tool.from) return this.#wiring(true);
        session.startWire(session.cursor);
        return this.#wiring(false);
      case "area":
        return this.#framing(point, true);
      case "select":
        return this.#selecting(event, point);
    }
  }

  #placing(): Handlers {
    return {
      move: (event) => this.#session.pointAt(this.#canvas.locate(event)),
      end: (event) => this.#session.place({ again: event.shiftKey }),
    };
  }

  /** A wire is drawn by dragging, or by clicking at each corner. */
  #wiring(isRunning: boolean): Handlers {
    const session = this.#session;
    return {
      move: (event) => session.pointAt(this.#canvas.locate(event)),
      end: () => {
        if (isRunning) session.fixWire();
        else if (this.#gesture?.moved) session.fixWire({ end: true });
      },
    };
  }

  #selecting(event: PointerEvent, point: GridPoint): Handlers {
    const session = this.#session;
    const hit = hitTest(session.document, point, this.#reach(event));
    if (!hit) {
      if (event.pointerType === "touch") return this.#panning(event);
      return this.#framing(point, event.shiftKey);
    }
    if (hit.kind === "pin" && !event.shiftKey) {
      session.startWire(hit.at);
      return this.#wiring(false);
    }
    if (hit.kind === "pin") return this.#framing(point, true);
    if (event.shiftKey) {
      session.toggle(hit.id);
      return NOTHING;
    }
    if (!session.selection.has(hit.id)) session.select([hit.id]);
    return this.#moving(point, hit.id);
  }

  #moving(start: GridPoint, id: string): Handlers {
    const session = this.#session;
    const { selection, document } = session;
    const alone = selection.size === 1 ? document.wires.find((wire) => wire.id === id) : undefined;
    return {
      move: (event) => {
        const { x, y } = subtract(this.#canvas.locate(event), start);
        const by = { x: Math.round(x), y: Math.round(y) };
        // One wire only slides sideways: along itself it would do nothing.
        if (alone && isHorizontal(alone)) by.x = 0;
        else if (alone) by.y = 0;
        session.drag(by);
      },
      end: () => {
        if (this.#gesture?.moved) session.drop();
        else session.select([id]);
      },
    };
  }

  #framing(start: GridPoint, keep: boolean): Handlers {
    const session = this.#session;
    const before = keep ? [...session.selection] : [];
    return {
      move: (event) => {
        this.box = boxAround([start, this.#canvas.locate(event)]);
        session.select([...before, ...within(session.document, this.box)]);
      },
      end: () => {
        this.box = null;
        if (!this.#gesture?.moved && !keep) session.select([]);
        else if (session.tool.kind === "area") session.setTool({ kind: "select" });
        else session.select(session.selection);
      },
    };
  }

  #panning(start: PointerEvent): Handlers {
    let last: { clientX: number; clientY: number } = start;
    return {
      move: (event) => {
        this.#canvas.viewport.pan(event.clientX - last.clientX, event.clientY - last.clientY);
        this.#canvas.refreshView();
        last = event;
      },
      end: () => {
        if (!this.#gesture?.moved && start.button === 0) this.#session.select([]);
      },
    };
  }

  #move(event: PointerEvent): void {
    if (this.#fingers.has(event.pointerId) && this.#fingers.size > 1) return this.#pinch(event);
    const gesture = this.#gesture;
    if (!gesture) {
      this.isOver = true;
      this.#session.pointAt(this.#canvas.locate(event));
      return;
    }
    if (event.pointerId !== gesture.start.pointerId) return;
    const { clientX, clientY } = gesture.start;
    const distance = Math.hypot(event.clientX - clientX, event.clientY - clientY);
    if (!gesture.moved && distance < STILL) return;
    gesture.moved = true;
    gesture.move(event);
  }

  #up(event: PointerEvent): void {
    this.#fingers.delete(event.pointerId);
    const gesture = this.#gesture;
    if (gesture?.start.pointerId !== event.pointerId) return;
    gesture.end(event);
    this.#gesture = null;
    if (event.pointerType === "touch") this.#leave();
  }

  #cancel(event: PointerEvent): void {
    this.#fingers.delete(event.pointerId);
    this.#abandon();
  }

  /** Drops what was begun, because the browser or a second finger took over. */
  #abandon(): void {
    if (!this.#gesture) return;
    this.#gesture = null;
    this.box = null;
    const { tool } = this.#session;
    // What is in the hand stays there: two fingers only look around.
    if (tool.kind === "wire") this.#session.setTool({ ...tool, from: null, done: [] });
    else this.#session.setTool(tool);
  }

  /** Two fingers: the points under them stay under them. */
  #pinch(event: PointerEvent): void {
    const [id, other] = [
      event.pointerId,
      [...this.#fingers.keys()].find((key) => key !== event.pointerId),
    ];
    const [before, fixed] = [this.#fingers.get(id), this.#fingers.get(other ?? -1)];
    if (!before || !fixed) return;
    const now = this.#canvas.offset(event);
    const length = (a: GridPoint) => Math.max(Math.hypot(a.x - fixed.x, a.y - fixed.y), 1);
    const { viewport } = this.#canvas;
    viewport.pan((now.x - before.x) / 2, (now.y - before.y) / 2);
    viewport.zoom(length(now) / length(before), (now.x + fixed.x) / 2, (now.y + fixed.y) / 2);
    this.#canvas.refreshView();
    this.#fingers.set(id, now);
  }

  #leave(): void {
    if (this.#gesture) return;
    this.isOver = false;
    this.#session.events.emit("view", undefined);
  }

  /** The wheel scrolls the page, unless the sheet is in use or ctrl is held. */
  #wheel(event: WheelEvent): void {
    const { element, viewport } = this.#canvas;
    if (!event.ctrlKey && !event.metaKey && !element.matches(":focus")) return;
    event.preventDefault();
    const { x, y } = this.#canvas.offset(event);
    const step = event.deltaMode === 0 ? event.deltaY : event.deltaY * 30;
    viewport.zoom(Math.exp(-Math.max(-120, Math.min(step, 120)) * 0.0022), x, y);
    this.#canvas.refreshView();
  }

  #doubleClick(): void {
    const { tool, selected } = this.#session;
    if (tool.kind === "wire") return this.#session.fixWire({ end: true });
    if (selected) this.#activate();
  }
}

const NOTHING: Handlers = { move: () => {}, end: () => {} };
