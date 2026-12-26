import { expect, test } from "vitest";
import { h } from "../../dom";
import { rove } from "./roving";

test("a row of buttons is one tab stop, and arrow keys go along it", () => {
  const [a, b, c] = [h("button"), h("button"), h("button")];
  const buttons = [a, b, c];
  const bar = h("div", {}, a, h("div", {}, b, c));
  document.body.append(bar);
  rove(bar);
  const stops = () => buttons.filter(({ tabIndex }) => tabIndex === 0);
  const press = (key: string, more = {}) =>
    document.activeElement?.dispatchEvent(
      new KeyboardEvent("keydown", { key, bubbles: true, ...more }),
    );
  expect(stops()).toEqual([a]);
  a.focus();
  press("ArrowRight");
  expect(document.activeElement).toBe(b);
  expect(stops()).toEqual([b]);
  press("End");
  press("ArrowDown");
  expect(document.activeElement).toBe(a);
  press("ArrowLeft");
  expect(document.activeElement).toBe(c);
  press("Home", { ctrlKey: true });
  expect(document.activeElement).toBe(c);
  bar.remove();
});
