/** Mouse, wheel, touch and keys on the screen. */

import type { Rect } from "../draw/layout";

/** Places and ways are shares of the plot: x from left to right, y from bottom to top. */
export interface Gestures {
  /** Where the plot lies in the element, or `null` when there is none. */
  area(): Rect | null;
  move(x: number, y: number): void;
  /** A factor below 1 shows less. */
  zoom(factor: number, x: number, y: number): void;
  fit(): void;
  /** Which cursor is within `reach` of `x`, if one is. */
  cursorAt(x: number, reach: number): 0 | 1 | null;
  placeCursor(cursor: 0 | 1, x: number): void;
  hover(x: number | null): void;
}

interface Point {
  x: number;
  y: number;
}

const WHEEL = 0.0015;
/** Pixels around a cursor that still take it. */
const REACH = { mouse: 7, touch: 22 };

export function listen(element: HTMLElement, gestures: Gestures): void {
  const pointers = new Map<number, Point>();
  let cursor: 0 | 1 | null = null;

  const shareOf = ({ clientX, clientY }: MouseEvent): (Point & { area: Rect }) | null => {
    const area = gestures.area();
    if (!area) return null;
    const { left, top } = element.getBoundingClientRect();
    return {
      area,
      x: (clientX - left - element.clientLeft - area.left) / area.width,
      y: 1 - (clientY - top - element.clientTop - area.top) / area.height,
    };
  };

  element.addEventListener("pointerdown", (event) => {
    const place = shareOf(event);
    if (!place || event.button !== 0) return;
    element.setPointerCapture(event.pointerId);
    pointers.set(event.pointerId, place);
    const reach = event.pointerType === "mouse" ? REACH.mouse : REACH.touch;
    cursor = pointers.size === 1 ? gestures.cursorAt(place.x, reach / place.area.width) : null;
    gestures.hover(null);
  });

  element.addEventListener("pointermove", (event) => {
    const place = shareOf(event);
    if (!place) return;
    const before = pointers.get(event.pointerId);
    if (!before) {
      const near = gestures.cursorAt(place.x, REACH.mouse / place.area.width);
      element.classList.toggle("scope-near-cursor", near !== null);
      const inside = place.x >= 0 && place.x <= 1 && place.y >= 0 && place.y <= 1;
      gestures.hover(inside && event.pointerType === "mouse" ? place.x : null);
      return;
    }
    if (cursor !== null) gestures.placeCursor(cursor, Math.max(0, Math.min(1, place.x)));
    else if (pointers.size === 1) gestures.move(before.x - place.x, before.y - place.y);
    else pinch([...pointers].find(([id]) => id !== event.pointerId)?.[1], before, place);
    pointers.set(event.pointerId, place);
  });

  /** The middle between two fingers moves the picture, their distance zooms it. */
  function pinch(other: Point | undefined, before: Point, now: Point): void {
    if (!other) return;
    const distance = (point: Point) => Math.max(0.02, Math.hypot(point.x - other.x, point.y - other.y));
    gestures.move((before.x - now.x) / 2, (before.y - now.y) / 2);
    gestures.zoom(distance(before) / distance(now), (now.x + other.x) / 2, (now.y + other.y) / 2);
  }

  const release = (event: PointerEvent) => {
    pointers.delete(event.pointerId);
    cursor = null;
  };
  element.addEventListener("pointerup", release);
  element.addEventListener("pointercancel", release);
  element.addEventListener("pointerleave", () => gestures.hover(null));
  element.addEventListener("dblclick", () => gestures.fit());

  element.addEventListener(
    "wheel",
    (event) => {
      // Without the focus or Ctrl, the wheel scrolls the page as everywhere else.
      if (!event.ctrlKey && document.activeElement !== element) return;
      const place = shareOf(event);
      if (!place) return;
      event.preventDefault();
      const lines = event.deltaMode === WheelEvent.DOM_DELTA_LINE ? 30 : 1;
      if (event.shiftKey || Math.abs(event.deltaX) > Math.abs(event.deltaY)) {
        return gestures.move(((event.deltaX || event.deltaY) * lines) / place.area.width, 0);
      }
      const speed = event.ctrlKey ? 4 : 1;
      gestures.zoom(Math.exp(event.deltaY * lines * WHEEL * speed), place.x, place.y);
    },
    { passive: false },
  );

  const keys: Record<string, () => void> = {
    ArrowLeft: () => gestures.move(-0.1, 0),
    ArrowRight: () => gestures.move(0.1, 0),
    ArrowUp: () => gestures.move(0, 0.1),
    ArrowDown: () => gestures.move(0, -0.1),
    "+": () => gestures.zoom(1 / 1.5, 0.5, 0.5),
    "=": () => gestures.zoom(1 / 1.5, 0.5, 0.5),
    "-": () => gestures.zoom(1.5, 0.5, 0.5),
    "0": () => gestures.fit(),
    Home: () => gestures.fit(),
  };
  element.addEventListener("keydown", (event) => {
    const press = keys[event.key];
    if (!press || event.ctrlKey || event.altKey || event.metaKey) return;
    event.preventDefault();
    press();
  });
}
