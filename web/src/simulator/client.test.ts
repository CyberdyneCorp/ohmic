import { beforeEach, expect, test, vi } from "vitest";
import type { CheckReport, SimulationEvent, SimulationResult } from "../contracts";
import { SimulatorClient } from "./client";
import { PAUSES } from "../retry";
import type { FromWorker, ToWorker } from "./messages";
import type { WorkerLike } from "./slot";

/** A worker that does what the test says. */
class FakeWorker implements WorkerLike {
  static all: FakeWorker[] = [];
  /** Whether a new worker is ready at once. */
  static isLoaded = true;
  #listener: WorkerLike["onmessage"] = null;
  onerror: WorkerLike["onerror"] = null;
  received: ToWorker[] = [];
  ended = false;

  constructor() {
    FakeWorker.all.push(this);
  }

  get onmessage(): WorkerLike["onmessage"] {
    return this.#listener;
  }

  set onmessage(listener: WorkerLike["onmessage"]) {
    this.#listener = listener;
    if (FakeWorker.isLoaded && !this.received.length) this.say({ type: "ready" });
  }

  postMessage(message: ToWorker): void {
    this.received.push(message);
  }

  terminate(): void {
    this.ended = true;
  }

  say(message: FromWorker): void {
    this.onmessage?.({ data: message } as MessageEvent<FromWorker>);
  }

  event(event: SimulationEvent): void {
    this.say({ type: "event", id: this.received.at(-1)?.id ?? 0, event });
  }
}

const report: CheckReport = {
  title: "t",
  diagnostics: [],
  notes: [],
  runnable: true,
  analyses: [{ name: "tran" }],
  points: 1,
  signals: [],
  requested: [],
};
const netlist = { text: "t", files: {} };
const variable = { quantity: "time", unit: "s", requested: false } as const;
const last = () => FakeWorker.all.at(-1) as FakeWorker;

function begin(worker: FakeWorker): void {
  worker.event({ type: "loaded", ...report });
  worker.event({ type: "point", index: 0, label: "", values: [], diagnostics: [], error: null });
  worker.event({
    type: "table",
    table: 0,
    point: 0,
    analysis: 0,
    name: "tran",
    complex: false,
    hasScale: true,
    outerSweeps: 0,
    buses: [],
    variables: [
      { ...variable, name: "time" },
      { ...variable, name: "v(a)" },
    ],
  });
}

function rows(worker: FakeWorker, ...times: number[]): void {
  const column = () => ({ real: Float64Array.from(times), imaginary: null });
  worker.event({ type: "rows", table: 0, count: times.length, columns: [column(), column()] });
}

let client: SimulatorClient;

beforeEach(() => {
  vi.useFakeTimers();
  FakeWorker.all = [];
  FakeWorker.isLoaded = true;
  client = new SimulatorClient(() => new FakeWorker());
});

test("a run reports what it has and then everything", async () => {
  const updates: SimulationResult[] = [];
  const finished = client.run({ netlist }, (result) => updates.push(result));
  const worker = last();
  begin(worker);
  rows(worker, 0, 1);
  vi.advanceTimersByTime(100);
  rows(worker, 2);
  expect(updates).toHaveLength(1);
  expect(updates[0]?.status).toBe("running");
  expect([...(updates[0]?.sets[0]?.scale?.real ?? [])]).toEqual([0, 1]);
  worker.event({ type: "table-end", table: 0, complete: true });
  worker.say({ type: "done", id: worker.received[0]?.id ?? 0 });
  const result = await finished;
  expect(result.status).toBe("done");
  expect([...(result.sets[0]?.waves[0]?.real ?? [])]).toEqual([0, 1, 2]);
  expect(updates).toHaveLength(2);
  expect(updates[1]).toBe(result);
  expect(worker.ended).toBe(false);
});

test("stopping ends the worker, keeps the results and starts a new worker later", async () => {
  const finished = client.run({ netlist });
  const first = last();
  begin(first);
  rows(first, 0, 1);
  client.stop();
  const result = await finished;
  expect([result.status, result.sets[0]?.length, first.ended]).toEqual(["stopped", 2, true]);
  void client.run({ netlist });
  expect(last()).not.toBe(first);
  expect(last().received).toHaveLength(1);
});

test("a new run stops the one before, whose late messages do not count", async () => {
  const one = client.run({ netlist });
  const first = last();
  const two = client.run({ netlist });
  expect((await one).status).toBe("stopped");
  first.say({ type: "done", id: 1 });
  begin(last());
  last().say({ type: "done", id: last().received[0]?.id ?? 0 });
  expect((await two).status).toBe("done");
});

test("after a crash the next run gets a new worker", async () => {
  const finished = client.run({ netlist });
  const first = last();
  first.say({ type: "crashed", message: "unreachable" });
  expect(await finished).toMatchObject({ status: "crashed", message: "unreachable" });
  expect(first.ended).toBe(true);
  const second = client.run({ netlist });
  last().onerror?.({ message: "out of memory" } as ErrorEvent);
  expect(await second).toMatchObject({ status: "crashed", message: "out of memory" });
});

test("a download that fails is tried again, and the simulation begins after it", async () => {
  FakeWorker.isLoaded = false;
  const begin = vi.fn();
  const finished = client.run({ netlist }, undefined, begin);
  last().say({ type: "unloaded", message: "network error" });
  // The file of the worker itself may be missing, too. Nobody says why then.
  vi.advanceTimersByTime(PAUSES[0] ?? 0);
  last().onerror?.({ message: "" } as ErrorEvent);
  vi.advanceTimersByTime(PAUSES[1] ?? 0);
  expect(FakeWorker.all).toHaveLength(3);
  expect(last().received).toEqual([]);
  expect(begin).not.toHaveBeenCalled();
  last().say({ type: "ready" });
  expect(begin).toHaveBeenCalledTimes(1);
  last().say({ type: "done", id: last().received[0]?.id ?? 0 });
  expect((await finished).status).not.toBe("unloaded");
});

test("without a connection the run ends after some attempts, and the next one tries again", async () => {
  FakeWorker.isLoaded = false;
  const finished = client.run({ netlist });
  for (const pause of [...PAUSES, 0]) {
    last().say({ type: "unloaded", message: "network error" });
    vi.advanceTimersByTime(pause);
  }
  expect(await finished).toMatchObject({ status: "unloaded", message: "network error" });
  expect(FakeWorker.all).toHaveLength(PAUSES.length + 1);
  void client.run({ netlist });
  expect(FakeWorker.all).toHaveLength(PAUSES.length + 2);
});

test("changes while the simulator loads do not begin the download again", async () => {
  FakeWorker.isLoaded = false;
  const first = client.run({ netlist });
  void client.run({ netlist: { text: "newer", files: {} } });
  expect((await first).status).toBe("stopped");
  expect(FakeWorker.all).toHaveLength(1);
  last().say({ type: "ready" });
  expect(last().received.map(({ request }) => request.netlist)).toEqual(["newer"]);
});

test("only the newest waiting check runs", async () => {
  const [a, b, c] = ["a", "b", "c"].map((text) => client.check({ netlist: { text, files: {} } }));
  const worker = last();
  expect(worker.received).toHaveLength(1);
  expect(await b).toBeNull();
  worker.say({ type: "report", id: worker.received[0]?.id ?? 0, report });
  expect(await a).toEqual(report);
  expect(worker.received[1]?.request.netlist).toBe("c");
  worker.say({ type: "crashed", message: "unreachable" });
  expect((await c)?.diagnostics[0]?.message).toContain("unreachable");
});

test("a check that hangs is given up", async () => {
  const check = client.check({ netlist });
  vi.advanceTimersByTime(20_000);
  expect((await check)?.diagnostics[0]?.message).toContain("too long");
  expect(last().ended).toBe(true);
});

test("checks do not disturb a simulation, and disposing ends both", async () => {
  const run = client.run({ netlist });
  const check = client.check({ netlist });
  expect(FakeWorker.all).toHaveLength(2);
  client.dispose();
  expect((await run).status).toBe("stopped");
  expect(await check).toBeNull();
  expect(FakeWorker.all.every((worker) => worker.ended)).toBe(true);
});
