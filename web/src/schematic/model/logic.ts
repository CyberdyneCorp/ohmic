/**
 * Digital parts, all of which become `N` elements: gates, and blocks with the
 * Verilog of a user, whose pins are the ports of the module.
 */

import type { ComponentKind, SchematicComponent } from "../../contracts";
import { lowerName } from "./case";
import { definitionOf, ONE_PIN } from "./catalogue";
import { gateModule } from "./gates";
import { cleaned, parseNumber } from "./numbers";
import { type Module, moduleOf, modulesIn, PortError } from "./verilog";

export const isLogic = (kind: ComponentKind): boolean => kind === "module" || gateModule(kind) !== null;

/** The levels, where they are not the usual ones. */
export const LEVELS: Record<string, string> = { vhigh: "5", vlow: "0" };

/** The names that `name=value` pairs set, or `null` if there is anything else. */
export function pairsOf(text: string): Map<string, string> | null {
  const pairs = new Map<string, string>();
  const rest = text.replace(/([a-z_]\w*)\s*=\s*(\{[^{}]*\}|[^\s={}]+)/gi, (_, key: string, value: string) => {
    pairs.set(key, value);
    return "";
  });
  return rest.trim() === "" ? pairs : null;
}

type Values = Record<string, string>;

const read = ({ values }: Pick<SchematicComponent, "values">, key: string): string =>
  values[key] ?? definitionOf("module").parameters.find((one) => one.key === key)?.initial ?? "";

export const sourceOf = (component: Pick<SchematicComponent, "values">): { file: string; text: string } => ({
  file: cleaned(read(component, "file")),
  text: read(component, "source"),
});

/** Whether a vector gets one pin, and not one for each bit. */
const hasBuses = (component: Pick<SchematicComponent, "values">): boolean =>
  read(component, "vectors") === ONE_PIN;

export interface LogicPin {
  name: string;
  isOutput: boolean;
  /** How many bits it stands for. */
  width: number;
}

type Found = { pins: LogicPin[]; mistake: null } | { pins: []; mistake: string };

/** The values of a part never change, a part gets others instead. */
const known = new WeakMap<Values, Found>();

/** The pins of a block with Verilog, or why there are none. */
export function logicPins(component: Pick<SchematicComponent, "values">): Found {
  const { values } = component;
  const found = known.get(values) ?? findPins(component);
  known.set(values, found);
  return found;
}

function findPins(component: Pick<SchematicComponent, "values">): Found {
  try {
    const { ports } = readModule(component);
    return { pins: hasBuses(component) ? ports : ports.flatMap(bitsOf(ports)), mistake: null };
  } catch (error) {
    if (!(error instanceof PortError)) throw error;
    return { pins: [], mistake: error.message };
  }
}

function readModule(component: Pick<SchematicComponent, "values">): Module {
  if (read(component, "source").trim() === "") throw new PortError("the source of the module is missing");
  // Netlists do not tell upper from lower case.
  const given = [...(pairsOf(read(component, "more")) ?? [])].map(([key, value]) => [lowerName(key), parseNumber(value)] as const);
  return moduleOf(read(component, "source"), cleaned(read(component, "module")), new Map(given));
}

/** `q3` to `q0` for a vector, the highest bit first as in a statement. */
const bitsOf = (ports: LogicPin[]) => (port: LogicPin): LogicPin[] => {
  if (port.width === 1) return [port];
  const isTaken = (name: string) => ports.some((other) => other.name === name);
  const base = bitNames(port.name, port.width).some(isTaken) ? `${port.name}_` : port.name;
  return bitNames(base, port.width).map((name) => ({ ...port, name, width: 1 }));
};

/** The names of the bits of a vector, the highest first. Bit 0 is the lowest, however the module counts. */
export const bitNames = (name: string, width: number): string[] =>
  width === 1 ? [name] : Array.from({ length: width }, (_, index) => `${name}${width - 1 - index}`);

/** The module that a new source most likely means: the one from before, or the first. */
export function moduleFor(source: string, before: string): string {
  const names = modulesIn(source);
  return names.includes(before) ? before : (names[0] ?? before);
}
