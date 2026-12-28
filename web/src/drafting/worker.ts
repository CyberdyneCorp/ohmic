/** Reads and draws a netlist, so that the page stays responsive. */

import type { DrawingRequest, NetlistDrawing, NetlistOutline } from "../contracts";
import { persistently } from "../retry";
import { drawOutline } from "../schematic/layout";
import { drawingOf } from "./failure";
import start, { outline } from "../wasm/ohmic_wasm.js";

interface WorkerScope {
  postMessage(message: NetlistDrawing): void;
  onmessage: ((message: MessageEvent<DrawingRequest>) => void) | null;
}

const scope = globalThis as unknown as WorkerScope;
const ready = persistently(() => start());

function draw({ netlist, old }: DrawingRequest): NetlistDrawing {
  const { text, files } = netlist;
  const request = { netlist: text, files, parameters: {}, analyses: [], limits: {} };
  const read: NetlistOutline = outline(request);
  const isWrong = read.diagnostics.some(({ severity }) => severity === "error");
  return isWrong ? { document: null, diagnostics: read.diagnostics } : drawOutline(read, old, files);
}

scope.onmessage = async ({ data }) => {
  scope.postMessage(await drawingOf(() => ready.then(() => draw(data))));
};
