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
