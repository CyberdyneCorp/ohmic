import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { SchematicEvents, SchematicHandle } from "../contracts";
import { emptySchematic } from "../contracts";
import { lastDrawing, mountSchematic, SCHEMATIC_EXAMPLES } from "./index";
import { loadDrafts, saveDraft } from "./storage";
import { fileNameOf } from "./view/dialogs";

let element: HTMLElement;
let editor: SchematicHandle;
let changes: SchematicEvents["change"][];

const example = (id: string) => {
  const found = SCHEMATIC_EXAMPLES.find((one) => one.id === id);
  if (!found) throw new Error(`no example ${id}`);
  return found.document;
};
const field = (name: string) => element.querySelector(`[name="${name}"]`) as HTMLInputElement;
const type = (name: string, text: string) => {
  field(name).value = text;
  field(name).dispatchEvent(new Event("input"));
};
const canvas = () => element.querySelector(".sch-canvas") as HTMLElement;
const press = (key: string, more = {}) =>
  canvas().dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, ...more }));

beforeEach(() => {
  vi.useFakeTimers();
  localStorage.clear();
  element = document.createElement("div");
  document.body.append(element);
  editor = mountSchematic(element, { document: example("zener-regulator") });
  changes = [];
  editor.on("change", (change) => changes.push(change));
});

afterEach(() => {
  editor.destroy();
  expect(element.childElementCount).toBe(0);
  element.remove();
  vi.useRealTimers();
});

test("shows every part, and values once they are known", () => {
  const { components } = editor.getDocument();
  expect(element.querySelectorAll(".sch-part")).toHaveLength(components.length);
  editor.setOperatingPoint([{ name: "i(v1)", value: -0.02, unit: "A" }]);
  vi.advanceTimersByTime(50);
  expect(canvas().textContent).toContain("-20.0 mA");
  type("title", "Other");
  vi.advanceTimersByTime(50);
  expect(canvas().textContent).not.toContain("-20.0 mA");
});

test("changes by the user are told, those by the page are not", () => {
  editor.setDocument(example("rc-low-pass"));
  expect(changes).toEqual([]);
  type("directives", ".op");
  expect(changes).toHaveLength(1);
  expect(changes[0]?.netlist).toBe(editor.getNetlist());
  expect(changes[0]?.netlist.text).toContain("\n.op\n");
});

test("the buttons for analyses name what the drawing has", () => {
  const { components } = editor.getDocument();
  const chip = (name: string) => {
    const chips = [...element.querySelectorAll<HTMLElement>(".sch-chip")];
    return chips.find(({ textContent }) => textContent === name) as HTMLElement;
  };
  const renamed = components.map((one) => (one.name === "V1" ? { ...one, name: "Vraw" } : one));
  editor.setDocument({ ...editor.getDocument(), components: renamed, directives: "" });
  vi.advanceTimersByTime(50);
  expect(chip("DC sweep").title).toBe(".dc Vraw 0 5 50m");
  chip("DC sweep").click();
  expect(editor.getDocument().directives).toBe(".dc Vraw 0 5 50m");
  editor.setDocument(emptySchematic());
  vi.advanceTimersByTime(50);
  expect(chip("Distortion").getAttribute("aria-disabled")).toBe("true");
  chip("Distortion").click();
  expect(editor.getDocument().directives).toBe("");
});

test("keys select a part, turn it and undo that", () => {
  press(".");
  press("r");
  expect(editor.getDocument().components[0]?.rotation).toBe(180);
  press("z", { ctrlKey: true });
  expect(editor.getDocument().components[0]?.rotation).toBe(90);
});

test("text from a drawing never becomes HTML", () => {
  const hostile = "<img src=x onerror=alert(1)>";
  const document = example("zener-regulator");
  editor.setDocument({
    ...document,
    title: hostile,
    components: document.components.map((component) => ({ ...component, name: hostile })),
  });
  vi.advanceTimersByTime(50);
  expect(element.querySelector("img")).toBeNull();
  expect(canvas().textContent).toContain(hostile);
});

test("problems are marked in the drawing", () => {
  editor.setDocument({ ...example("zener-regulator"), wires: [] });
  vi.advanceTimersByTime(50);
  expect(element.querySelectorAll(".sch-open").length).toBeGreaterThan(0);
});

test("what the user changes is saved, and nothing else", () => {
  vi.advanceTimersByTime(1000);
  expect(loadDrafts()).toEqual([]);
  type("title", "Mine");
  vi.advanceTimersByTime(1000);
  type("title", "Mine, better");
  editor.setDocument(emptySchematic());
  expect(loadDrafts().map((draft) => draft.document.title)).toEqual(["Mine, better"]);
  expect(lastDrawing()?.title).toBe("Mine, better");
});

test("damaged storage is no reason to fail", () => {
  saveDraft("good", emptySchematic());
  const [good] = JSON.parse(localStorage.getItem("ohmic.drawings") ?? "[]");
  localStorage.setItem(
    "ohmic.drawings",
    JSON.stringify([null, { id: 1 }, good, { ...good, document: {} }]),
  );
  expect(loadDrafts()).toHaveLength(1);
  localStorage.setItem("ohmic.drawings", "{");
  expect(loadDrafts()).toEqual([]);
  expect(lastDrawing()).toBeNull();
});

test("file names are plain", () => {
  expect(fileNameOf({ ...emptySchematic(), title: "../A <b>: ü 5 V" })).toBe("a-b-5-v.ohmic.json");
  expect(fileNameOf({ ...emptySchematic(), title: "??" })).toBe("circuit.ohmic.json");
});

const slider = () => element.querySelector<HTMLInputElement>(".slider-range") as HTMLInputElement;
const slide = (position: number) => {
  slider().value = String(position);
  slider().dispatchEvent(new Event("input"));
};
/** Selects the first resistor of the drawing, and gives it a slider. */
const addSlider = () => {
  const { id } = editor.getDocument().components.find(({ name }) => name === "R1")!;
  editor.reveal(id);
  vi.advanceTimersByTime(50);
  element.querySelector<HTMLElement>('[aria-label="Slider for Resistance"]')?.click();
  vi.advanceTimersByTime(50);
};
const valueOfR1 = () => editor.getDocument().components.find(({ name }) => name === "R1")?.values["value"];

test("a slider moves a value, and letting go is one step of undo", () => {
  const slid = vi.fn();
  editor.on("slid", slid);
  addSlider();
  expect(slider().getAttribute("aria-valuetext")).toBe("330 Ω");
  expect(changes.at(-1)?.isSliding).toBe(false);
  slider().dispatchEvent(new Event("pointerdown"));
  for (let position = 110; position <= 200; position += 10) {
    slide(position);
    vi.advanceTimersByTime(300);
  }
  slider().dispatchEvent(new Event("change"));
  expect(slid).toHaveBeenCalledOnce();
  expect(changes.at(-1)).toMatchObject({ isSliding: true });
  expect(changes.at(-1)?.netlist.text).toContain("3.3k");
  expect(valueOfR1()).toBe("3.3k");
  // The next move is a step of its own.
  slider().dispatchEvent(new Event("pointerdown"));
  slide(0);
  press("z", { ctrlKey: true });
  expect(valueOfR1()).toBe("3.3k");
  press("z", { ctrlKey: true });
  expect(valueOfR1()).toBe("330");
  vi.advanceTimersByTime(50);
  expect(slider().getAttribute("aria-valuetext")).toBe("330 Ω");
});

test("an exact value stretches the range of its slider", () => {
  addSlider();
  const field = element.querySelector<HTMLInputElement>(".slider-value") as HTMLInputElement;
  const enter = (text: string) => {
    field.value = text;
    field.dispatchEvent(new Event("change"));
    vi.advanceTimersByTime(50);
  };
  enter("-3");
  expect(valueOfR1()).toBe("330");
  expect(element.querySelector(".slider-mistake")?.textContent).toContain("negative");
  field.dispatchEvent(new Event("input"));
  enter("1meg");
  expect(valueOfR1()).toBe("1meg");
  expect(editor.getDocument().sliders).toMatchObject([{ low: 33, high: 1e6 }]);
});

test("moving a slider ends a mistake in its field", () => {
  addSlider();
  const field = element.querySelector<HTMLInputElement>(".slider-value") as HTMLInputElement;
  field.value = "abc";
  field.dispatchEvent(new Event("change"));
  expect(field.getAttribute("aria-invalid")).toBe("true");
  slide(200);
  expect([field.value, field.getAttribute("aria-invalid")]).toEqual(["3.3k", "false"]);
  expect(element.querySelector(".slider-mistake")?.textContent).toBe("");
});

test("the range of a slider can be changed, and the slider removed", () => {
  addSlider();
  element.querySelector<HTMLElement>(".slider-more")?.click();
  const inputs = [...element.querySelectorAll<HTMLInputElement>(".slider-settings input")];
  const set = (index: number, text: string) => {
    const field = inputs[index]!;
    field.value = text;
    field.dispatchEvent(new Event("change"));
    vi.advanceTimersByTime(50);
  };
  expect(inputs.slice(0, 2).map(({ value }) => value)).toEqual(["33", "3.3k"]);
  set(1, "10");
  expect(element.querySelector(".slider-settings .slider-mistake")?.textContent).toContain("above its start");
  set(1, "1k");
  const [scale] = [...element.querySelectorAll<HTMLSelectElement>(".slider-settings select")];
  scale!.value = "linear";
  scale!.dispatchEvent(new Event("change"));
  vi.advanceTimersByTime(50);
  expect(editor.getDocument().sliders).toMatchObject([{ low: 33, high: 1000, log: false, step: 10 }]);
  [...element.querySelectorAll("button")].find(({ textContent }) => textContent === "Remove")?.click();
  vi.advanceTimersByTime(50);
  expect(editor.getDocument().sliders).toBeUndefined();
  expect(element.querySelector<HTMLElement>(".sliders")?.hidden).toBe(true);
});

test("a .param gets a slider from its button", () => {
  editor.setDocument(example("rlc-resonance"));
  type("directives", ".param load=2k\n.tran 1u 1m");
  vi.advanceTimersByTime(50);
  [...element.querySelectorAll<HTMLElement>(".sch-chip-switch")].find(({ textContent }) => textContent === "load")?.click();
  vi.advanceTimersByTime(50);
  slide(200);
  expect(editor.getDocument().directives).toBe(".param load=20k\n.tran 1u 1m");
});
