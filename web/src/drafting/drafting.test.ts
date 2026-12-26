import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { type DrawingRequest, emptySchematic } from "../contracts";
import { drawingOf } from "./failure";
import { createDraftsman, type DraftWorker } from "./index";

class FakeWorker implements DraftWorker {
  onmessage: DraftWorker["onmessage"] = null;
  onerror: DraftWorker["onerror"] = null;
  onmessageerror: DraftWorker["onmessageerror"] = null;
  postMessage = vi.fn();
  terminate = vi.fn();
}

const request: DrawingRequest = { netlist: { text: "t", files: {} }, old: emptySchematic() };
const drawing = { document: emptySchematic(), isChange: false, notes: [] };
let workers: FakeWorker[];
let draw: ReturnType<typeof createDraftsman>;

beforeEach(() => {
  vi.useFakeTimers();
  workers = [];
  draw = createDraftsman(() => {
    const worker = new FakeWorker();
    workers.push(worker);
    return worker;
  });
});

afterEach(() => {
  expect(workers.every(({ terminate }) => terminate.mock.calls.length === 1)).toBe(true);
  vi.useRealTimers();
});

test("gives the drawing of a worker", async () => {
  const answer = draw(request);
  expect(workers[0]?.postMessage).toHaveBeenCalledWith(request);
  workers[0]?.onmessage?.({ data: drawing } as MessageEvent);
  expect(await answer).toEqual(drawing);
});

test("a newer request replaces one that is not done", async () => {
  const first = draw(request);
  const second = draw(request);
  expect(await first).toBeNull();
  workers[1]?.onmessage?.({ data: drawing } as MessageEvent);
  expect(await second).toEqual(drawing);
});

test("a worker that fails or takes too long gives an error", async () => {
  const crashed = draw(request);
  workers[0]?.onerror?.(new ErrorEvent("error", { message: "out of memory" }));
  expect(await crashed).toMatchObject({ document: null, diagnostics: [{ severity: "error" }] });
  const slow = draw(request);
  vi.advanceTimersByTime(30_000);
  expect(await slow).toMatchObject({ document: null, diagnostics: [{ message: expect.stringContaining("too long") }] });
});

test("an error while drawing reaches the page at once", async () => {
  const broken = drawingOf(() => Promise.reject(new Error("The title is too long")));
  expect(await broken).toMatchObject({
    document: null,
    diagnostics: [{ severity: "error", message: "the netlist could not be drawn: The title is too long" }],
  });
  expect(await drawingOf(() => Promise.resolve(drawing))).toBe(drawing);
});
