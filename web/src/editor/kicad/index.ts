/** Schematics of KiCad among opened files, which become a netlist. */

import type { Diagnostic } from "../../contracts";
import type { OpenedFile } from "../files/names";

/** The request of `crates/ohmic-wasm/src/schematic.rs`. */
export interface Drawing {
  files: Record<string, string>;
}

export interface Conversion {
  /** `null` when there are errors. */
  netlist: string | null;
  /** The file of the first sheet. */
  sheet: string | null;
  /** Their places are in the files of the drawing. */
  diagnostics: Diagnostic[];
}

export interface Converted {
  /** The netlist and the files that it may need. */
  files: OpenedFile[];
  warnings: string[];
}

/** The part of `Worker` that is used here, so that tests can replace it. */
export interface DrawingWorker {
  postMessage(drawing: Drawing): void;
  terminate(): void;
  onmessage: ((message: MessageEvent<Conversion | string>) => void) | null;
  onerror: ((error: ErrorEvent) => void) | null;
}

const SCHEMATIC = /\.kicad_sch$/i;
/** Files of KiCad that a netlist cannot include. */
const OF_KICAD = /\.(kicad_\w+|wbk)$/i;
/** Milliseconds after which a conversion is given up. */
const TIMEOUT = 30_000;
/** More messages than these help nobody. */
const MOST_MESSAGES = 8;

const startWorker = (): DrawingWorker =>
  new Worker(new URL("./worker.ts", import.meta.url), { type: "module" });

export const hasSchematic = (files: OpenedFile[]): boolean => files.some(({ name }) => SCHEMATIC.test(name));

/** Puts the netlist in the place of the drawing. Fails with sentences for the user. */
export async function convertDrawing(opened: OpenedFile[], start = startWorker): Promise<Converted> {
  const files = Object.fromEntries(opened.map(({ name, text }) => [name, text]));
  const { netlist, sheet, diagnostics } = await ask({ files }, start);
  const texts = diagnostics.slice(0, MOST_MESSAGES).map(sentence);
  if (diagnostics.length > texts.length) texts.push(`There are ${diagnostics.length - texts.length} more messages.`);
  if (netlist === null) throw new Error(texts.join("\n"));
  const name = (sheet ?? "board").replace(SCHEMATIC, ".cir");
  // Another netlist would take the place of the new one.
  const others = opened.filter(({ name }) => !OF_KICAD.test(name) && !/\.cir$/i.test(name));
  return { files: [{ name, text: netlist }, ...others], warnings: texts };
}

function sentence({ severity, message, hint, place }: Diagnostic): string {
  const where = place?.file ? ` (${place.file}, line ${place.line})` : "";
  return `${severity === "error" ? "Error" : "Warning"}: ${message}${where}${hint ? `. ${hint}` : ""}`;
}

function ask(drawing: Drawing, start: () => DrawingWorker): Promise<Conversion> {
  return new Promise((resolve, reject) => {
    const worker = start();
    const end = (answer: Conversion | string) => {
      clearTimeout(timer);
      worker.terminate();
      if (typeof answer === "string") reject(new Error(`The schematic could not be read: ${answer}`));
      else resolve(answer);
    };
    const timer = setTimeout(() => end("it takes too long"), TIMEOUT);
    worker.onmessage = ({ data }) => end(data);
    worker.onerror = (error) => {
      error.preventDefault();
      end(error.message || "the reader was not downloaded. Check the connection and try again");
    };
    worker.postMessage(drawing);
  });
}
