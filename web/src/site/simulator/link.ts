/**
 * Circuits in links: JSON, compressed, in letters that an address can hold.
 * Whoever wrote a link is unknown, so everything in it is checked, and only a
 * small circuit runs by itself, for a limited time.
 */

import type { Circuit } from "../../contracts";
import { ReadError, readSchematic } from "../../schematic/model/read";

/** The first letter tells later formats apart. */
const FORMAT = "a";
/** Bytes of JSON. Links that unpack to more are refused. */
const MOST_BYTES = 1_000_000;
/** Letters of a circuit in a link. Browsers and chat programs cut longer addresses. */
export const MOST_LINK = 8000;
/** Letters of JSON up to which a circuit from a link runs by itself, */
const SMALL = 8000;
/** and for how many milliseconds. */
export const LINK_TIME = 10_000;

export const isSmall = (circuit: Circuit): boolean => JSON.stringify(circuit).length <= SMALL;

/** Where a circuit waits that is too large for an address: a page of the documentation leaves it for the simulator. */
export const HANDED_OVER = "handed-over";

const sizeOf = (circuit: Circuit): number => new TextEncoder().encode(JSON.stringify(circuit)).length;

/** The circuit as a link carries it, or `null` if it is too large even without its drawing. */
export async function packCircuit(circuit: Circuit): Promise<string | null> {
  const { isEdited: _own, ...whole } = { isEdited: false, ...circuit };
  const text = await encodeCircuit(whole);
  if (text.length <= MOST_LINK && sizeOf(whole) <= MOST_BYTES) return text;
  if (whole.kind === "schematic" || !whole.schematic) return null;
  return packCircuit({ kind: "netlist", netlist: whole.netlist });
}

export async function encodeCircuit(circuit: Circuit): Promise<string> {
  const packed = await through(new TextEncoder().encode(JSON.stringify(circuit)), new CompressionStream("deflate-raw"));
  const letters = btoa(Array.from(packed, (byte) => String.fromCharCode(byte)).join(""));
  return FORMAT + letters.replaceAll("+", "-").replaceAll("/", "_").replaceAll("=", "");
}

/** Gives `null` for anything that is not a circuit. */
export async function decodeCircuit(text: string): Promise<Circuit | null> {
  if (!text.startsWith(FORMAT) || text.length > MOST_LINK) return null;
  try {
    const letters = atob(text.slice(1).replaceAll("-", "+").replaceAll("_", "/"));
    const packed = Uint8Array.from(letters, (letter) => letter.charCodeAt(0));
    const bytes = await through(packed, new DecompressionStream("deflate-raw"));
    return checkCircuit(JSON.parse(new TextDecoder().decode(bytes)));
  } catch {
    return null;
  }
}

async function through(
  bytes: Uint8Array<ArrayBuffer>,
  stream: CompressionStream | DecompressionStream,
): Promise<Uint8Array> {
  const reader = new Blob([bytes]).stream().pipeThrough(stream).getReader();
  const parts: Uint8Array[] = [];
  let length = 0;
  for (let next = await reader.read(); !next.done; next = await reader.read()) {
    parts.push(next.value);
    length += next.value.length;
    if (length <= MOST_BYTES) continue;
    await reader.cancel();
    throw new Error("the circuit is too large");
  }
  const whole = new Uint8Array(length);
  let at = 0;
  for (const part of parts) {
    whole.set(part, at);
    at += part.length;
  }
  return whole;
}

const isRecord = (value: unknown): value is Record<string, unknown> =>
  typeof value === "object" && value !== null && !Array.isArray(value);
const isTexts = (value: unknown): value is Record<string, string> =>
  isRecord(value) && Object.values(value).every((one) => typeof one === "string");

/** Gives `null` unless `value` has the form of a circuit. Only what is known is taken over. */
export function checkCircuit(value: unknown): Circuit | null {
  if (!isRecord(value)) return null;
  const { kind, netlist, schematic, files = {} } = value;
  try {
    if (kind === "schematic" && isTexts(files)) {
      return { kind, schematic: readSchematic(schematic), files };
    }
    if (kind !== "netlist" || !isRecord(netlist)) return null;
    const { text, files: included } = netlist;
    if (typeof text !== "string" || !isTexts(included)) return null;
    return {
      ...{ kind, netlist: { text, files: included } },
      ...(schematic !== undefined && { schematic: readSchematic(schematic) }),
      ...(value["isEdited"] === true && { isEdited: true }),
    };
  } catch (error) {
    if (error instanceof ReadError) return null;
    throw error;
  }
}
