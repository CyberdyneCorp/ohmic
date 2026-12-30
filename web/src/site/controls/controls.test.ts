import { afterEach, expect, test, vi } from "vitest";
import { type Axis, lines, place } from "./axis";
import { showDeck } from "./deck";
import { Knob, type KnobOptions, position, valueAt } from "./knob";
import { spice } from "./spice";
import { pushButtons } from "./switch";
import { Tube } from "./tube";

afterEach(() => document.body.replaceChildren());

test.for([
  [4700, "4.7k"],
  [1e6, "1meg"],
  [0.5, "500m"],
  [-2, "-2"],
  [0, "0"],
  [40e-15, "40f"],
  [999.9, "1k"],
  [100e-9, "100n"],
] as const)("%d is written as %s", ([value, text]) => {
  expect(spice(value)).toBe(text);
});

test("axes place values from 0 to 1", () => {
  const even: Axis = { from: -5, to: 5, unit: "V" };
  expect([place(even, -5), place(even, 0), place(even, 5)]).toEqual([0, 0.5, 1]);
  const decades: Axis = { from: 10, to: 1000, unit: "Hz", log: true };
  expect(place(decades, 100)).toBeCloseTo(0.5);
});

test("a logarithmic graticule has its strong lines at the decades", () => {
  const found = lines({ from: 10, to: 1000, unit: "Hz", log: true }, 10);
  expect(found.filter(({ strong }) => strong).map(({ value }) => value)).toEqual([10, 100, 1000]);
  expect(found).toHaveLength(19);
});

const options: KnobOptions = {
  ...{ label: "Load", from: 1, to: 100, value: 10, log: true, channel: 1 },
  format: (value) => `${value} F`,
  onChange: vi.fn(),
};

test("a knob turns by keyboard and says its value", () => {
  const knob = new Knob(options);
  const input = knob.element.querySelector("input") as HTMLInputElement;
  expect(input.value).toBe("50");
  input.value = "100";
  input.dispatchEvent(new Event("input"));
  expect(knob.value).toBe(100);
  expect(options.onChange).toHaveBeenCalledExactlyOnceWith(100);
  expect(input.getAttribute("aria-valuetext")).toBe("100 F");
});

test("a knob says once that it was let go, and only after a turn", () => {
  const onRelease = vi.fn();
  const knob = new Knob({ ...options, onRelease });
  const input = knob.element.querySelector("input") as HTMLInputElement;
  const dial = knob.element.querySelector("svg") as SVGElement;
  input.dispatchEvent(new Event("change"));
  expect(onRelease).not.toHaveBeenCalled();
  for (const place of ["60", "70"]) {
    input.value = place;
    input.dispatchEvent(new Event("input"));
  }
  expect(onRelease).not.toHaveBeenCalled();
  input.dispatchEvent(new Event("change"));
  expect(onRelease).toHaveBeenCalledOnce();
  dial.dispatchEvent(new Event("dblclick"));
  expect(knob.value).toBe(10);
  expect(onRelease).toHaveBeenCalledTimes(2);
});

test("places of a knob and their values belong together", () => {
  for (const at of [0, 0.25, 0.5, 1]) expect(position(options, valueAt(options, at))).toBeCloseTo(at, 1);
});

test("one push-button is down, and choosing another reports it", () => {
  const onChoose = vi.fn();
  const choices = [{ id: "a", title: "A" }, { id: "b", title: "B" }];
  const element = pushButtons("Letters", choices, onChoose);
  document.body.append(element);
  const [first, second] = element.querySelectorAll("input");
  expect(first?.checked).toBe(true);
  second?.click();
  expect(onChoose).toHaveBeenCalledExactlyOnceWith("b");
});

test("a deck is shown as text, with its lines told apart", () => {
  const element = document.createElement("pre");
  const text = "Title\nR1 a 0 <b>4.7k</b>\n* note\n.op\n";
  showDeck(element, text, (line) => line.startsWith(".op"));
  expect(element.textContent).toBe(text);
  expect(element.querySelector("b")).toBeNull();
  expect(element.querySelector(".deck-number")?.textContent).toBe("0");
  expect(element.querySelector(".deck-comment")?.textContent).toBe("* note");
  expect(element.querySelector(".deck-new")?.textContent).toBe(".op\n");
});

test("a tube names its traces, or prints numbers", () => {
  const tube = new Tube("Test");
  document.body.append(tube.element);
  const axis = { from: 0, to: 8, unit: "V" };
  const trace = { name: "v(a)", channel: 1, x: [0, 1], y: [0, 1], axis } as const;
  tube.draw({ x: { from: 0, to: 1, unit: "s" }, y: axis, unlabelled: true, traces: [trace] });
  expect(tube.element.textContent).toBe("v(a) 1.0 V/div100 ms/div");
  // Half of the screen has half of the divisions.
  tube.draw({ x: { from: 0, to: 1, unit: "s" }, y: axis, unlabelled: true, traces: [{ ...trace, band: [0.5, 1] }] });
  expect(tube.element.textContent).toBe("v(a) 2.0 V/div100 ms/div");
  tube.print("Values", [["v(a)", "1 V"]]);
  expect(tube.element.textContent).toBe("Valuesv(a)1 V");
  tube.destroy();
  expect(document.body.childElementCount).toBe(0);
});
