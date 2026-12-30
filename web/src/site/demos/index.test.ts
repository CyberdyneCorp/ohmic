import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { SimulationResult } from "../../contracts";
import { loadRecording } from "../records";
import { mountDemos } from "./index";
import { SimulationQueue } from "./queue";

let end: (result: SimulationResult) => void;

beforeEach(() => {
  vi.stubGlobal("Worker", class {});
  vi.stubGlobal(
    "IntersectionObserver",
    class {
      readonly #see: (entries: { isIntersecting: boolean }[]) => void;
      constructor(see: (entries: { isIntersecting: boolean }[]) => void) {
        this.#see = see;
      }
      observe = () => queueMicrotask(() => this.#see([{ isIntersecting: true }]));
      disconnect = () => {};
    },
  );
});

afterEach(() => vi.unstubAllGlobals());

/** The same result with another period. */
function slower(result: SimulationResult): SimulationResult {
  const copy = structuredClone(result);
  for (const { analyses } of copy.points) {
    for (const { measurements } of analyses) {
      for (const one of measurements) if (one.name === "period") one.value = 4e-3;
    }
  }
  return copy;
}

/** A page with one chip, and the netlists that it asks for. */
function chip(name: string): { page: HTMLElement; netlists: string[] } {
  const slots = ["status", "tube", "choice", "knobs", "readings", "remark"];
  const page = document.createElement("main");
  page.innerHTML = `<div data-demo="${name}">${slots.map((name) => `<div data-slot="${name}"></div>`).join("")}</div>`;
  const netlists: string[] = [];
  const queue = new SimulationQueue({
    check: async () => null,
    run: ({ netlist }) => {
      netlists.push(netlist.text);
      return new Promise((done) => (end = done));
    },
    stop: vi.fn(),
    dispose: vi.fn(),
  });
  mountDemos(page, { queue, open: vi.fn(), onDestroy: vi.fn() });
  return { page, netlists };
}

test("a chip shows its first live result after the recording", async () => {
  const { page } = chip("timer");
  const readings = page.querySelector('[data-slot="readings"]');
  await vi.waitFor(() => expect(readings?.textContent).toContain("479.8 Hz"), 5000);
  end(slower(await loadRecording("timer-astable")));
  await vi.waitFor(() => expect(page.textContent).toContain("Live: simulated"));
  expect(readings?.textContent).toContain("250.0 Hz");
});

test("the buck converter keeps its knobs in another view, and waits until they are let go", async () => {
  const { page, netlists } = chip("buck");
  await vi.waitFor(() => expect(netlists).toHaveLength(1), 5000);
  const status = () => page.querySelector('[data-slot="status"]')?.textContent;
  end(await loadRecording("buck-load"));
  await vi.waitFor(() => expect(status()).toContain("Live: simulated"));
  const knob = (name: string) => page.querySelector<HTMLInputElement>(`input[aria-label="${name}"]`)!;
  knob("KD").value = "0";
  knob("KD").dispatchEvent(new Event("input"));
  expect(status()).toBe("Let go of the knob to simulate");
  expect(netlists).toHaveLength(1);
  knob("KD").dispatchEvent(new Event("change"));
  expect(status()).toBe("Simulating");
  expect(netlists.at(-1)).toMatch(/kd=0\n/);

  const loop = page.querySelector<HTMLInputElement>('input[value="buck-loop"]')!;
  loop.dispatchEvent(new Event("change"));
  // What still runs for the first view does not appear in this one.
  end(await loadRecording("buck-load"));
  await vi.waitFor(() => expect(netlists).toHaveLength(3));
  expect(status()).toBe("Simulating");
  expect(knob("KD").getAttribute("aria-valuetext")).toBe("0");
  expect(netlists.at(-1)).toMatch(/^The loop of a buck converter[^]* kd=0 /);
  end(await loadRecording("buck-loop"));
  await vi.waitFor(() => expect(status()).toContain("Live: simulated"));
  expect(page.textContent).toContain("below zero");
});
