import { expect, test, vi } from "vitest";
import type { Diagnostic } from "../../contracts";
import { type Conversion, convertDrawing, type DrawingWorker, hasSchematic } from "./index";

/** A worker that gives the same answer to everything. */
function answering(answer: Conversion | string) {
  const worker: DrawingWorker = {
    postMessage: () => queueMicrotask(() => worker.onmessage?.({ data: answer } as MessageEvent)),
    terminate: vi.fn<() => void>(),
    onmessage: null,
    onerror: null,
  };
  return worker;
}

const file = (name: string, text = "") => ({ name, text });
const problem = (severity: "error" | "warning", message: string): Diagnostic => ({
  ...{ severity, code: "E1507", message, hint: "open it" },
  place: { file: "board.kicad_sch", from: 0, to: 1, line: 7, column: 1 },
});

test("the netlist takes the place of the drawing, and libraries stay", async () => {
  const diagnostics = [problem("warning", "R1 is odd")];
  const worker = answering({ netlist: "t\n.end\n", sheet: "Board.kicad_sch", diagnostics });
  const opened = [file("Board.kicad_sch"), file("in.kicad_sch"), file("Board.kicad_pro"), file("a.wbk"), file("m.lib", "* m")];
  expect(hasSchematic(opened)).toBe(true);
  const { files, warnings } = await convertDrawing(opened, () => worker);
  expect(files).toEqual([file("Board.cir", "t\n.end\n"), file("m.lib", "* m")]);
  expect(warnings).toEqual(["Warning: R1 is odd (board.kicad_sch, line 7). open it"]);
  expect(worker.terminate).toHaveBeenCalledOnce();
});

test("errors are sentences, and not too many of them", async () => {
  const diagnostics = Array.from({ length: 20 }, (_, index) => problem("error", `no ${index}`));
  const worker = answering({ netlist: null, sheet: "a.kicad_sch", diagnostics });
  const failed = convertDrawing([file("a.kicad_sch")], () => worker);
  await expect(failed).rejects.toThrow(/^Error: no 0 .*\n[^]*There are 12 more messages\.$/);
});

test("a reader that fails or takes too long says so", async () => {
  const crashed = convertDrawing([file("a.kicad_sch")], () => answering("out of memory"));
  await expect(crashed).rejects.toThrow("could not be read: out of memory");
  vi.useFakeTimers();
  const silent = { ...answering(""), postMessage: () => {} };
  const slow = expect(convertDrawing([file("a.kicad_sch")], () => silent)).rejects.toThrow("too long");
  await vi.advanceTimersByTimeAsync(30_000);
  await slow;
  vi.useRealTimers();
});
