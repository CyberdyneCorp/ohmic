/** Reads a schematic of KiCad, so that the page stays responsive. */

import { persistently } from "../../retry";
import start, { convertSchematic } from "../../wasm/ohmic_wasm.js";
import type { Conversion, Drawing } from "./index";

interface WorkerScope {
  postMessage(message: Conversion | string): void;
  onmessage: ((message: MessageEvent<Drawing>) => void) | null;
}

const scope = globalThis as unknown as WorkerScope;
const ready = persistently(() => start());

/** The answer is a conversion, or a sentence about why there is none. */
scope.onmessage = async ({ data }) => {
  try {
    await ready;
    scope.postMessage(convertSchematic(data) as Conversion);
  } catch (error) {
    scope.postMessage(error instanceof Error ? error.message : String(error));
  }
};
