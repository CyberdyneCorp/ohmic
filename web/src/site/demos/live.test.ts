import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { SimulationRequest, SimulationResult, Simulator } from "../../contracts";
import { loadRecording } from "../records";
import { Live } from "./live";
import { SimulationQueue } from "./queue";

type End = (result: SimulationResult) => void;

let running: { text: string; end: End }[];
let simulator: Simulator;
let queue: SimulationQueue;
let good: SimulationResult;
const show = vi.fn();

/** Loading a recording takes as long as it takes. */
const recorded = () => vi.waitFor(() => expect(show).toHaveBeenCalledTimes(1), 5000);
const settle = () => new Promise((done) => setTimeout(done, 20));

beforeEach(async () => {
  // The test environment has no workers, which browsers do.
  vi.stubGlobal("Worker", class {});
  running = [];
  show.mockClear();
  good = await loadRecording("ringing");
  simulator = {
    check: async () => null,
    run: ({ netlist }: SimulationRequest) =>
      new Promise((end) => running.push({ text: netlist.text, end })),
    stop: vi.fn(() => running.at(-1)?.end({ ...good, status: "stopped" })),
    dispose: vi.fn(),
  };
  queue = new SimulationQueue(simulator);
});

afterEach(() => vi.unstubAllGlobals());

const live = () => new Live({ key: "test", queue, show });

test("simulations run one after another, and only the newest of a key waits", async () => {
  const first = queue.run("a", "one");
  const skipped = queue.run("a", "two");
  const last = queue.run("a", "three");
  await expect(skipped).resolves.toBeNull();
  expect(running.map(({ text }) => text)).toEqual(["one"]);
  running[0]?.end(good);
  expect((await first)?.result).toBe(good);
  await settle();
  running[1]?.end(good);
  expect((await last)?.milliseconds).toBeGreaterThanOrEqual(0);
  expect(running.map(({ text }) => text)).toEqual(["one", "three"]);
});

test("a pause stops the simulation, which runs again afterwards", async () => {
  const answer = queue.run("a", "one");
  queue.pause();
  await settle();
  expect(running).toHaveLength(1);
  queue.resume();
  running[1]?.end(good);
  expect((await answer)?.result).toBe(good);
});

test("a result that comes while a knob is held does not call itself live", async () => {
  const example = live();
  void example.run("deck");
  example.wait("Let go");
  running[0]?.end(good);
  await settle();
  expect(show).toHaveBeenLastCalledWith(good, "deck");
  expect(example.status.textContent).toBe("Let go");
  void example.run("new deck");
  running[1]?.end(good);
  await settle();
  expect(example.status.dataset["state"]).toBe("live");
});

test("a recording is shown first, and says so", async () => {
  const example = live();
  void example.run("deck", "ringing");
  await recorded();
  expect(example.status.dataset["state"]).toBe("recorded");
  running[0]?.end(good);
  await settle();
  expect(show).toHaveBeenLastCalledWith(good, "deck");
  expect(example.status.dataset["state"]).toBe("live");
});

test("without WebAssembly the recording stays", async () => {
  vi.stubGlobal("WebAssembly", undefined);
  const example = live();
  await example.run("deck", "ringing");
  expect(show).toHaveBeenCalledTimes(1);
  expect(running).toHaveLength(0);
  expect(example.status.textContent).toContain("no WebAssembly");
});

test("when the simulator cannot be loaded, the recording stays and the reason is shown", async () => {
  const example = live();
  const end = example.run("deck", "ringing");
  running[0]?.end({ ...good, status: "unloaded", message: "network error" });
  await end;
  expect(show).toHaveBeenCalledTimes(1);
  expect(example.status.textContent).toContain("Recorded result: the simulator could not be downloaded");
  expect(example.status.dataset["state"]).toBe("recorded");
});

test("a result of the example before is not shown any more", async () => {
  const example = live();
  void example.run("first", "ringing");
  await recorded();
  show.mockClear();
  void example.run("second", "clipping");
  await recorded();
  show.mockClear();
  running[0]?.end(good);
  await settle();
  expect(show).not.toHaveBeenCalled();
});
