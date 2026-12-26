/**
 * Circuits in links: JSON, compressed, in letters that an address can hold.
 * Whoever wrote a link is unknown, so everything in it is checked, and opening
 * one never starts a simulation.
 */

import type { Circuit, ComponentKind, SchematicDocument } from "../../contracts";
import { SCHEMATIC_VERSION } from "../../contracts";

/** The first letter tells later formats apart. */
const FORMAT = "a";
/** Bytes of JSON. Links that unpack to more are refused. */
const MOST_BYTES = 1_000_000;
/** Browsers and chat programs cut longer addresses. */
export const MOST_LINK = 8000;

const KINDS = {
  ...{ ground: 1, label: 1, resistor: 1, potentiometer: 1, capacitor: 1, inductor: 1, transformer: 1 },
  ...{ "voltage-source": 1, "current-source": 1, switch: 1, diode: 1, zener: 1, npn: 1, pnp: 1 },
  ...{ nmos: 1, pmos: 1, njf: 1, pjf: 1, opamp: 1 },
} satisfies Record<ComponentKind, 1>;

export async function encodeCircuit(circuit: Circuit): Promise<string> {
  const packed = await through(new TextEncoder().encode(JSON.stringify(circuit)), new CompressionStream("deflate-raw"));
  const letters = btoa(Array.from(packed, (byte) => String.fromCharCode(byte)).join(""));
  return FORMAT + letters.replaceAll("+", "-").replaceAll("/", "_").replaceAll("=", "");
}

/** Gives `null` for anything that is not a circuit. */
export async function decodeCircuit(text: string): Promise<Circuit | null> {
  if (!text.startsWith(FORMAT)) return null;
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

type Fields = Record<string, unknown>;

const isFields = (value: unknown): value is Fields =>
  typeof value === "object" && value !== null && !Array.isArray(value);
const isTexts = (value: unknown): value is Record<string, string> =>
  isFields(value) && Object.values(value).every((one) => typeof one === "string");
const isPoint = (value: unknown) =>
  isFields(value) && Number.isSafeInteger(value["x"]) && Number.isSafeInteger(value["y"]);
const areTexts = (fields: Fields, names: string[]) => names.every((name) => typeof fields[name] === "string");

/** Gives `null` unless `value` has the form of a circuit. */
export function checkCircuit(value: unknown): Circuit | null {
  if (!isFields(value)) return null;
  const { kind, netlist, schematic } = value;
  if (kind === "netlist" && isFields(netlist)) {
    const { text, files } = netlist;
    if (typeof text === "string" && isTexts(files)) return { kind, netlist: { text, files } };
  }
  if (kind === "schematic" && isSchematic(schematic)) return { kind, schematic };
  return null;
}

function isSchematic(value: unknown): value is SchematicDocument {
  if (!isFields(value) || value["version"] !== SCHEMATIC_VERSION) return false;
  const { components, wires } = value;
  return (
    areTexts(value, ["title", "directives"]) &&
    Array.isArray(components) &&
    components.every(isComponent) &&
    Array.isArray(wires) &&
    wires.every((wire) => isFields(wire) && areTexts(wire, ["id"]) && isPoint(wire["from"]) && isPoint(wire["to"]))
  );
}

function isComponent(value: unknown): boolean {
  if (!isFields(value) || !areTexts(value, ["id", "kind", "name"])) return false;
  const { kind, at, rotation, mirrored, values } = value;
  return (
    Object.hasOwn(KINDS, String(kind)) &&
    isPoint(at) &&
    [0, 90, 180, 270].includes(rotation as number) &&
    typeof mirrored === "boolean" &&
    isTexts(values)
  );
}
