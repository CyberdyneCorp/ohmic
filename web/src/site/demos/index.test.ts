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

test("a chip shows its first live result after the recording", async () => {
  const slots = ["status", "tube", "choice", "knobs", "readings", "remark"];
  const page = document.createElement("main");
  page.innerHTML = `<div data-demo="timer">${slots.map((name) => `<div data-slot="${name}"></div>`).join("")}</div>`;
  const queue = new SimulationQueue({
    check: async () => null,
    run: () => new Promise((done) => (end = done)),
    stop: vi.fn(),
    dispose: vi.fn(),
  });
  mountDemos(page, { queue, open: vi.fn(), onDestroy: vi.fn() });
  const readings = page.querySelector('[data-slot="readings"]');
  await vi.waitFor(() => expect(readings?.textContent).toContain("479.8 Hz"), 5000);
  end(slower(await loadRecording("timer-astable")));
  await vi.waitFor(() => expect(page.textContent).toContain("Live: simulated"));
  expect(readings?.textContent).toContain("250.0 Hz");
});
