/** What the scripts do with a lesson. The simulator is a stand-in whose simulations end when a test says so. */

import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { SimulationRequest, SimulationResult } from "../contracts";
import { mountLesson } from "./lesson";

interface Call {
  text: string;
  begin: () => void;
  end: (value?: number, status?: string, errors?: string[]) => Promise<void>;
}

const { calls, stop } = vi.hoisted(() => {
  const calls: Call[] = [];
  return { calls, stop: vi.fn(() => void calls.at(-1)?.end()) };
});

const settle = async () => {
  for (let i = 0; i < 30; i++) await Promise.resolve();
  await vi.dynamicImportSettled();
};

const resultOf = (value: number, status = "done", errors: string[] = []) =>
  ({
    status,
    progress: { fraction: 1, text: "" },
    diagnostics: errors.map((message) => ({ severity: "error", code: "E", message, hint: null, place: null })),
    analyses: [{ name: "op", kind: "op" }],
    points: [{ index: 0, label: "", error: null, parameters: [], analyses: [{ name: "op", measurements: [], fourier: [], texts: [], error: null }] }],
    sets: [
      { id: 0, name: "op", analysis: 0, point: 0, length: 1, scale: null, outer: [], waves: [{ name: "v(out)", unit: "V", real: Float64Array.of(value), imaginary: null }] },
    ],
  }) as unknown as SimulationResult;

vi.mock("./tools", async (original) => ({
  ...(await original<typeof import("./tools")>()),
  simulator: {
    stop,
    run: ({ netlist }: SimulationRequest, _update: unknown, begin: () => void) =>
      new Promise<SimulationResult>((resolve) => {
        const end = (value = 3, status = "done", errors: string[] = []) => (resolve(resultOf(value, status, errors)), settle());
        calls.push({ text: netlist.text, begin, end });
      }),
  },
}));

let seen: (index: number, isIntersecting?: boolean) => void = () => {};

const figure = (n: number, auto = "data-auto") =>
  `<figure class="circuit" id="circuit-${n}" data-circuit ${auto}><pre class="deck" aria-label="Netlist"><code>T${n}\nR2 out 0 1k\n.op\n.end\n</code></pre><div class="circuit-bar"><a class="button" href="#">Open in the simulator</a></div></figure>`;
const note = (kind: string, on: number, text: string) => `<span hidden data-note="${kind}" data-on="${on}" data-text="${text}"></span>`;

async function mount(html: string): Promise<void> {
  document.body.innerHTML = `<main>${html}</main>`;
  mountLesson(document);
  vi.runOnlyPendingTimers();
  await settle();
}

const button = (name: string | RegExp, index = 0) =>
  [...document.querySelectorAll("button")].filter(({ textContent, hidden }) => !hidden && textContent?.trim().match(name))[index]!;
const deck = (n = 1) => document.querySelector(`#circuit-${n} pre`)?.textContent ?? "";

beforeEach(() => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  calls.length = 0;
  stop.mockClear();
  vi.stubGlobal(
    "IntersectionObserver",
    class {
      targets: Element[] = [];
      constructor(notify: (entries: object[]) => void) {
        seen = (index, isIntersecting = true) => notify([{ target: this.targets[index], isIntersecting }]);
      }
      observe(target: Element) {
        this.targets.push(target);
      }
    },
  );
  vi.stubGlobal("matchMedia", () => ({ matches: false, addEventListener: () => {} }));
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

test("a netlist runs once when it comes into view, after the one before it", async () => {
  await mount(figure(1) + figure(2));
  await settle();
  expect(calls).toHaveLength(0);
  seen(0);
  seen(1);
  await settle();
  expect(calls.map(({ text }) => text.slice(0, 2))).toEqual(["T1"]);
  await calls[0]!.end();
  expect(calls).toHaveLength(2);
  expect(document.querySelector("#circuit-1 .circuit-result")?.textContent).toContain("3.000 V");
  await calls[1]!.end();
  seen(0, false);
  seen(0);
  await settle();
  expect(calls).toHaveLength(2);
});

test("a netlist that left the view before its turn waits for the next time", async () => {
  await mount(figure(1) + figure(2));
  seen(0);
  seen(1);
  await settle();
  seen(1, false);
  await calls[0]!.end();
  expect(calls).toHaveLength(1);
  seen(1);
  await settle();
  expect(calls).toHaveLength(2);
});

test("nothing runs by itself outside lessons, or when the browser saves data", async () => {
  await mount(figure(1, ""));
  expect(() => seen(0)).not.toThrow();
  await settle();
  vi.stubGlobal("navigator", { connection: { saveData: true } });
  await mount(figure(1));
  await settle();
  expect(calls).toHaveLength(0);
  button("Run").click();
  await settle();
  expect(calls).toHaveLength(1);
});

test("Run buttons pressed one after another wait in a queue, and none ends another", async () => {
  await mount(figure(1) + figure(2) + figure(3));
  for (const index of [0, 0, 0]) button("^Run$", index).click();
  await settle();
  expect(calls).toHaveLength(1);
  expect(document.querySelector("#circuit-3 [role=status]")?.textContent).toMatch(/after the simulation before it/);
  for (const index of [0, 1, 2]) await calls[index]!.end();
  expect(calls.map(({ text }) => text.slice(0, 2))).toEqual(["T1", "T2", "T3"]);
  expect(document.body.textContent).not.toContain("Stopped");
  expect(stop).not.toHaveBeenCalled();
});

test("Run while the page runs the netlist by itself keeps that simulation", async () => {
  await mount(figure(1));
  seen(0);
  await settle();
  expect(button("^Run$")).toBeDefined();
  button("^Run$").click();
  await settle();
  expect(calls).toHaveLength(1);
  expect(stop).not.toHaveBeenCalled();
  expect(button("^Stop$")).toBeDefined();
  await calls[0]!.end();
  expect(document.querySelector(".circuit-result")?.textContent).toContain("3.000 V");
});

test("only the simulation counts for the limit, not the loading, and none that somebody asked for", async () => {
  await mount(figure(1));
  seen(0);
  await settle();
  vi.advanceTimersByTime(60_000);
  expect(stop).not.toHaveBeenCalled();
  calls[0]!.begin();
  vi.advanceTimersByTime(3_100);
  await settle();
  expect(stop).toHaveBeenCalledOnce();
  expect(document.body.textContent).toContain("Press Run to let it finish");
  button("^Run$").click();
  await settle();
  calls[1]!.begin();
  vi.advanceTimersByTime(60_000);
  expect(stop).toHaveBeenCalledOnce();
});

test("a step changes the netlist, shows its lines and numbers, and is undone", async () => {
  await mount(`${figure(1)}<ul><li>Make it 2k. ${note("try", 1, "with R2 out 0 2k")}</li></ul>`);
  button(/^Try R2 out 0 2k/).click();
  await settle();
  expect(deck()).toContain("R2 out 0 2k");
  expect(document.querySelector(".deck-new")?.textContent).toBe("R2 out 0 2k\n");
  // The numbers of the text are needed too, as nothing ran before.
  expect(calls[0]!.text).toContain("1k");
  await calls[0]!.end(3);
  await calls[1]!.end(4.5);
  const panel = document.querySelector(".step-panel")!;
  expect(panel.querySelector("ins")?.textContent).toBe("+ R2 out 0 2k\n");
  expect(panel.querySelector("tbody")?.textContent).toBe("v(out)3.000 V4.500 V");
  button(/^Undo$/).click();
  await settle();
  expect(deck()).toContain("R2 out 0 1k");
  expect(document.querySelector(".circuit-result")?.textContent).toContain("3.000 V");
  expect(button(/^Try R2/)).toBeDefined();
  expect(calls).toHaveLength(2);
});

test("a step shows the tests that fail in a finished simulation", async () => {
  await mount(`${figure(1)}<p>A ${note("try", 1, "with R2 out 0 2k")}</p>`);
  button(/^Try/).click();
  await settle();
  await calls[0]!.end();
  await calls[1]!.end(3, "done", ["the assertion failed"]);
  expect(document.querySelector(".step-bar")?.textContent).toContain("a test has failed");
  expect(document.querySelector(".step-errors")?.textContent).toBe("the assertion failed");
});

test("a second step takes the first one back", async () => {
  await mount(`${figure(1)}<p>A ${note("try", 1, "with R2 out 0 2k")}</p><p>B ${note("try", 1, "adding R3 out 0 5k")}</p>`);
  button(/^Try/).click();
  button(/^Add/).click();
  expect(deck()).toContain("R2 out 0 1k");
  expect(deck()).toContain("R3 out 0 5k");
  expect(button(/^Try R2/)).toBeDefined();
});

test("one change has one button, also behind two numbers", async () => {
  const twice = note("try", 1, "without R2");
  await mount(`${figure(1)}<p>1 V ${twice} and 2 V ${twice}</p>`);
  expect(document.querySelectorAll(".step")).toHaveLength(1);
});

test("an answer is compared with the changed circuit", async () => {
  await mount(figure(1) + note("ask", 1, "ask v(out) in V within 2 %: op v(out) with R2 out 0 2k"));
  const field = document.querySelector<HTMLInputElement>(".ask-field")!;
  const verdict = document.querySelector<HTMLElement>(".ask-verdict")!;
  const answer = async (text: string, value: number | null) => {
    field.value = text;
    button("Check").click();
    await settle();
    if (value !== null) await calls.at(-1)!.end(value);
    return `${verdict.dataset["state"]}: ${verdict.textContent}`;
  };
  expect(await answer("soon", null)).toMatch(/^wrong: Write a number in V/);
  expect(calls).toHaveLength(0);
  expect(await answer("4.5 mV", 4.5)).toMatch(/^wrong: .*power of ten/);
  expect(await answer("4.55", 4.5)).toBe("right: Right. The simulation gives 4.500 V.");
  expect(calls[0]!.text).toContain("R2 out 0 2k");
  expect(deck()).toContain("R2 out 0 1k");
});

test("a slider moves the value in the netlist and keeps the first result", async () => {
  await mount(figure(1) + note("slide", 1, "slide: R2 out 0 [100 to 10k]"));
  seen(0);
  await settle();
  await calls[0]!.end();
  const slider = document.querySelector<HTMLInputElement>("input[type=range]")!;
  expect(slider.getAttribute("aria-valuetext")).toContain("1");
  slider.value = slider.max;
  slider.dispatchEvent(new Event("input", { bubbles: true }));
  slider.dispatchEvent(new Event("change", { bubbles: true }));
  await settle();
  expect(deck()).toContain("R2 out 0 10k");
  expect(calls).toHaveLength(2);
  expect(calls[1]!.text).toContain("10k");
});

test("a changed file keeps the colours of its other lines", async () => {
  const file = `<figure data-file="a.v"><pre class="code"><code><span class="code-keyword">module</span> a;\nx = 1;\n<span class="code-keyword">endmodule</span>\n</code></pre></figure>`;
  await mount(`${file}${figure(1).replace("data-circuit", 'data-circuit="a.v"')}<p>${note("try", 1, "in a.v: x = 1 -> x = 2")}</p>`);
  button(/^Change a\.v/).click();
  const pre = document.querySelector("[data-file] pre")!;
  expect(pre.textContent?.trimEnd()).toBe("module a;\nx = 2;\nendmodule");
  expect(pre.querySelectorAll(".code-keyword")).toHaveLength(2);
  expect(pre.querySelector(".deck-new")?.textContent).toBe("x = 2;\n");
});

test("a question that takes over what began by itself makes Run a Stop button", async () => {
  await mount(figure(1) + note("ask", 1, "ask v(out) in V within 2 %: op v(out)"));
  seen(0);
  await settle();
  expect(button("^Run$")).toBeDefined();
  document.querySelector<HTMLInputElement>(".ask-field")!.value = "3";
  button("Check").click();
  await settle();
  expect(calls).toHaveLength(1);
  expect(button("^Run$")).toBeUndefined();
  expect(button("^Stop$")).toBeDefined();
  await calls[0]!.end(3);
  expect(document.querySelector(".ask-verdict")?.textContent).toMatch(/^Right/);
});

const shared = (steps: string) =>
  `<figure data-file="a.v"><pre class="code"><code>x = 1;\n</code></pre></figure>${figure(1)}${figure(2)}`.replaceAll("data-circuit", 'data-circuit="a.v"') + steps;

test("Undo changes of a file takes back the step of any netlist that reads it", async () => {
  await mount(shared(`<p>${note("try", 1, "in a.v: x = 1 -> x = 2")}</p>`));
  button(/^Change a\.v/).click();
  expect(button(/^Undo$/)).toBeDefined();
  button(/^Undo changes$/).click();
  expect(document.querySelector("[data-file] pre")?.textContent).toContain("x = 1;");
  expect(button(/^Undo$/)).toBeUndefined();
  expect(document.querySelector<HTMLElement>(".step-panel")?.hidden).toBe(true);
});

test("of the netlists that read a file, only one has a step at a time", async () => {
  await mount(shared(`<p>${note("try", 1, "in a.v: x = 1 -> x = 2")}</p><p>${note("try", 2, "in a.v: x = 1 -> x = 3")}</p>`));
  button(/^Change a\.v/).click();
  button(/^Change a\.v/).click();
  const file = () => document.querySelector("[data-file] pre")?.textContent;
  expect(file()).toContain("x = 3;");
  button(/^Undo$/).click();
  expect(file()).toContain("x = 1;");
  expect(button(/^Undo$/)).toBeUndefined();
});

test("a netlist that fails on purpose shows its error again after a step", async () => {
  await mount(`${figure(1)}<p>${note("try", 1, "with R2 out 0 2k")}</p>`);
  seen(0);
  await settle();
  await calls[0]!.end(0, "failed");
  button(/^Try R2/).click();
  await settle();
  await calls[1]!.end(4.5);
  expect(document.querySelector(".circuit-result")?.textContent).toContain("Finished");
  button(/^Undo$/).click();
  expect(document.querySelector(".circuit-result")?.textContent).toContain("An analysis failed");
  expect(document.querySelector(".circuit-result")?.textContent).not.toContain("4.500 V");
  expect(calls).toHaveLength(2);
});

test("a netlist whose own result is not known runs again when its changes are undone", async () => {
  await mount(figure(1));
  button("^Change$").click();
  const field = document.querySelector("textarea")!;
  field.value = field.value.replace("1k", "2k");
  field.dispatchEvent(new Event("input"));
  button("^Run$").click();
  await settle();
  await calls[0]!.end(4.5);
  button(/^Undo changes$/).click();
  await settle();
  expect(calls.map(({ text }) => /out 0 (..)/.exec(text)?.[1])).toEqual(["2k", "1k"]);
  await calls[1]!.end(3);
  expect(document.querySelector(".circuit-result")?.textContent).toContain("3.000 V");
});

test("Undo changes during a simulation ends it, so that its result does not come later", async () => {
  await mount(figure(1));
  seen(0);
  await settle();
  await calls[0]!.end(3);
  button("^Change$").click();
  const field = document.querySelector("textarea")!;
  field.value = field.value.replace("1k", "2k");
  button("^Run$").click();
  await settle();
  button(/^Undo changes$/).click();
  await settle();
  await calls[1]!.end(4.5);
  expect(deck()).toContain("R2 out 0 1k");
  expect(document.querySelector(".circuit-result")?.textContent).toContain("3.000 V");
  expect(button("^Run$")).toBeDefined();
});
