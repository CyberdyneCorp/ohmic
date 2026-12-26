/** Files from and to the computer. */

import { h } from "../../dom";
import type { OpenedFile } from "./names";

/** Model libraries are far smaller; more than this is a mistake. */
const MAX_BYTES = 8 * 2 ** 20;

/** Fails with a sentence for the user. */
export async function readFile(file: File): Promise<OpenedFile> {
  if (file.size > MAX_BYTES) throw new Error(`${file.name} is larger than 8 MB.`);
  const text = decode(await file.arrayBuffer());
  if (text.includes("\0")) throw new Error(`${file.name} is not a text file.`);
  return { name: file.name, text: normalized(text) };
}

/** Old model libraries are often Latin-1, for a µ or a °. */
function decode(bytes: ArrayBuffer): string {
  try {
    return new TextDecoder("utf-8", { fatal: true }).decode(bytes);
  } catch {
    return new TextDecoder("latin1").decode(bytes);
  }
}

/** Lines of a document end with `\n`. */
export function normalized(text: string): string {
  return text.replace(/\r\n?/g, "\n");
}

export function saveFile(name: string, parts: BlobPart[], type = "text/plain"): void {
  const address = URL.createObjectURL(new Blob(parts, { type: `${type};charset=utf-8` }));
  h("a", { href: address, download: name.split("/").at(-1) ?? name }).click();
  // The browser needs the address until the download has started.
  setTimeout(() => URL.revokeObjectURL(address), 10_000);
}
