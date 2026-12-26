import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { SchematicDocument, SimulationResult, Simulator, WorkbenchHandle } from "../contracts";
import { loadFixture } from "../fixtures";
import { mountSchematic } from "../schematic";
import { mountScope } from "../scope";
import { mountWorkbench } from "./index";
import { mountPlainEditor } from "./plain-editor";

const drawing: SchematicDocument = {
  version: 1,
  title: "Load",
  components: [
    {
      id: "a",
      kind: "resistor",
      name: "R1",
      at: { x: 0, y: 0 },
      rotation: 0,
      mirrored: false,
      values: { value: "1000" },
    },
  ],
  wires: [],
  directives: ".op",
};

let element: HTMLElement;
let bench: WorkbenchHandle;
let answer: SimulationResult;
const simulator = {
  check: vi.fn(async () => null),
  run: vi.fn(async (_request, onUpdate) => {
    onUpdate?.(answer);
    return answer;
  }),
  stop: vi.fn(),
  dispose: vi.fn(),
} satisfies Simulator;

const text = () => element.querySelector("textarea:not(.sch-directives)") as HTMLTextAreaElement;
const press = (name: string) => {
  const buttons = [...element.querySelectorAll("button")];
  const button = buttons.find((button) => button.textContent?.startsWith(name));
  if (!button) throw new Error(`no button ${name}`);
  button.click();
};

/** Changes the drawing, by its title. */
function rename(title: string): void {
  const input = element.querySelector('.sch input[name="title"]') as HTMLInputElement;
  input.value = title;
  input.dispatchEvent(new Event("input"));
}

function type(value: string): void {
  text().value = value;
  text().dispatchEvent(new Event("input"));
}

beforeEach(async () => {
  vi.useFakeTimers();
  vi.clearAllMocks();
  answer = await loadFixture("failed");
  element = document.createElement("div");
  document.body.append(element);
  bench = mountWorkbench(element, {
    ...{ simulator, mountSchematic, mountScope },
    mountEditor: mountPlainEditor,
  });
});

afterEach(() => {
  bench.destroy();
  expect(element.childElementCount).toBe(0);
});

test("the netlist follows the drawing until somebody edits it", () => {
  bench.open({ kind: "schematic", schematic: drawing });
  expect(text().value).toContain("R1 r1_a r1_b 1000");
  rename("Heavy load");
  expect(text().value).toContain("Heavy load");
  expect(bench.getCircuit().kind).toBe("schematic");
  type("Mine\nR1 a 0 5\n.op\n");
  expect(bench.getCircuit().kind).toBe("netlist");
  rename("Light load");
  expect(text().value).toContain("Mine");
  press("Use the drawing");
  expect(text().value).toContain("Light load");
  expect(bench.getCircuit().kind).toBe("schematic");
});

test("a netlist is checked once after typing", () => {
  type("a");
  type("ab");
  vi.advanceTimersByTime(1000);
  expect(simulator.check).toHaveBeenCalledTimes(1);
});

test("a run shows waveforms and values", async () => {
  answer = await loadFixture("rc-step");
  bench.run();
  expect(element.querySelectorAll(".scope-trace").length).toBeGreaterThan(0);
  expect(element.querySelector(".readings")?.textContent).toContain("thalf693.2 µ");
});

test("messages are text and lead to their line", () => {
  const place = { file: null, from: 2, to: 4, line: 2, column: 1 };
  const message = "<img src=x onerror=alert(1)>";
  const diagnostic = { severity: "error", code: "E1", message, hint: null, place } as const;
  answer = { ...answer, diagnostics: [diagnostic] };
  bench.open({ kind: "netlist", netlist: { text: "abcdefg", files: {} } }, { run: true });
  expect(element.querySelector("img")).toBeNull();
  expect(element.textContent).toContain(message);
  press("Line 2");
  expect([text().selectionStart, text().selectionEnd]).toEqual([2, 4]);
});
