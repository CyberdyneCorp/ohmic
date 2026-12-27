/** A rotary knob without ends, as an encoder: it only says which way it turned. */

import { h } from "../../dom";
import type { Control } from "./fields";

export interface KnobOptions {
  label: string;
  /** Called for every step, with 1 to the right and -1 to the left. */
  turn(direction: 1 | -1): void;
  value(): number;
  /** The value for people. */
  text(): string;
  enabled?(): boolean;
}

/** Pixels of a drag for one step. */
const STEP = 9;
const ANGLE = 24;

const KEYS: Record<string, 1 | -1> = {
  ArrowRight: 1,
  ArrowUp: 1,
  ArrowLeft: -1,
  ArrowDown: -1,
};

/** Without an exponent, which screen readers do not have to understand. */
const plain = (value: number): string => (Math.abs(value) < 1e-6 ? value.toFixed(20) : String(value));

/** Turns by keys, by dragging, by the wheel when it has the focus, or by clicks on its sides. */
export function knob({ label, turn, value, text, enabled }: KnobOptions): Control {
  const cap = h("span", { class: "scope-knob-cap", "aria-hidden": "true" });
  const dial = h("div", { class: "scope-knob-dial", role: "slider", tabindex: 0, "aria-label": label }, cap);
  const reading = h("output", { class: "scope-knob-value" });
  const name = h("span", { class: "scope-knob-label", "aria-hidden": "true" }, label);
  const element = h("div", { class: "scope-knob" }, name, dial, reading);
  let angle = 0;
  const allowed = () => enabled?.() ?? true;

  function step(direction: 1 | -1): void {
    if (!allowed()) return;
    angle += direction * ANGLE;
    cap.style.rotate = `${angle}deg`;
    turn(direction);
  }

  dial.addEventListener("keydown", (event) => {
    const direction = KEYS[event.key];
    if (!direction || event.ctrlKey || event.altKey || event.metaKey) return;
    event.preventDefault();
    step(direction);
  });
  dial.addEventListener(
    "wheel",
    (event) => {
      if (document.activeElement !== dial) return;
      event.preventDefault();
      step(event.deltaY < 0 ? 1 : -1);
    },
    { passive: false },
  );
  dial.addEventListener("pointerdown", (event) => {
    if (event.button !== 0) return;
    dial.setPointerCapture(event.pointerId);
    let [x, y, dragged] = [event.clientX, event.clientY, false];
    const move = (next: PointerEvent) => {
      // To the right and up both mean more.
      let way = next.clientX - x - (next.clientY - y);
      while (Math.abs(way) >= STEP) {
        dragged = true;
        step(way > 0 ? 1 : -1);
        way -= Math.sign(way) * STEP;
        [x, y] = [next.clientX - way, next.clientY];
      }
    };
    const end = (last: PointerEvent) => {
      dial.removeEventListener("pointermove", move);
      dial.removeEventListener("pointerup", end);
      dial.removeEventListener("pointercancel", end);
      if (dragged || last.type !== "pointerup") return;
      const { left, width } = dial.getBoundingClientRect();
      step(last.clientX < left + width / 2 ? -1 : 1);
    };
    dial.addEventListener("pointermove", move);
    dial.addEventListener("pointerup", end);
    dial.addEventListener("pointercancel", end);
  });

  return {
    element,
    refresh() {
      const shown = text();
      if (reading.textContent !== shown) reading.textContent = shown;
      dial.setAttribute("aria-valuenow", plain(value()));
      dial.setAttribute("aria-valuetext", shown);
      dial.setAttribute("aria-disabled", String(!allowed()));
    },
  };
}
