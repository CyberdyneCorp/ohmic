/**
 * Compares a drawing with the netlist beside it. The tests see to it that neither changes
 * alone, and the page finds out whether the drawing still shows what a changed netlist says.
 */

import { generateNetlist, readCircuit } from "../../schematic/model/netlist";
import type { SchematicComponent } from "../../contracts";
import type { Block, Drawing } from "./drawing";

interface Element {
  nodes: string[];
  /** What follows the nodes; only for parts whose value is one. */
  value: string;
}

/** The number of nodes to compare. The bulk of a MOSFET, which has no pin, is left out. */
const NODES: Record<string, number> = { R: 2, C: 2, L: 2, V: 2, I: 2, D: 2, Q: 3, M: 3, J: 3, X: 3, T: 4 };
const WITH_VALUE = "RCLVI";

/** The statements outside subcircuits, each on one line. */
function statements(netlist: string): string[] {
  const [, ...lines] = netlist.toLowerCase().replace(/\n\+/g, " ").split("\n");
  const outside: string[] = [];
  let depth = 0;
  for (const line of lines) {
    if (line.startsWith(".subckt")) depth += 1;
    if (depth === 0) outside.push(line.replace(/;.*/, "").replace(/\s+/g, " ").trim());
    if (line.startsWith(".ends")) depth -= 1;
  }
  return outside;
}

function readElement(statement: string): [string, Element] {
  const words = statement.split(" ");
  const letter = statement.charAt(0).toUpperCase();
  // The nodes of a digital part may stand in brackets, and its model comes last. A `null` is an input that is not used.
  if (letter === "A") {
    const nodes = words.slice(1, -1).map((word) => word.replace(/[[\]]/g, ""));
    return [words[0] ?? "", { nodes: nodes.filter((node) => node !== "null"), value: "" }];
  }
  // How many nodes a module has is known to its file only. The model behind them does no harm.
  if (letter === "N") return [words[0] ?? "", { nodes: words.slice(1), value: "" }];
  // Nor has a chip a fixed number. Behind its nodes stands `file=`.
  if (letter === "B" && statement.includes("file=")) {
    return [words[0] ?? "", { nodes: words.slice(1, words.findIndex((word) => word.includes("="))), value: "" }];
  }
  const count = NODES[letter];
  // No drawing has such a part, so nothing more is compared.
  if (count === undefined) return [words[0] ?? "", { nodes: [], value: "" }];
  const rest = words.slice(count + 1).join(" ").replace(/^dc /, "");
  return [words[0] ?? "", { nodes: words.slice(1, count + 1), value: WITH_VALUE.includes(letter) ? rest : "" }];
}

function elements(netlist: string): Map<string, Element> {
  const found = statements(netlist).filter((line) => /^[a-z]/.test(line)).map(readElement);
  return new Map(found.map(([name, { nodes, value }]) => [name, { nodes: nodes.map(withZero), value }]));
}

/** Netlists of KiCad call the ground `GND`. */
const withZero = (node: string) => (node === "gnd" ? "0" : node);


/** Labels that nobody sees at the pins of all blocks, which are no parts of the editor. */
export function pinLabels(blocks: readonly Block[], nameOf: (block: string, pin: number) => string): SchematicComponent[] {
  return blocks.flatMap(({ name, pins }) =>
    pins.map(([x, y], index) => ({
      ...{ id: `${name} ${index}`, kind: "label" as const, name: nameOf(name, index), at: { x, y } },
      ...{ rotation: 0 as const, mirrored: false, values: {} },
    })),
  );
}

/** The blocks of a drawing as elements: the labels find out where their pins are connected. */
function blockElements({ document, blocks }: Drawing): [string, Element][] {
  const labels = pinLabels(blocks, (block, pin) => `${block}_pin_${pin}`);
  const { nodes } = readCircuit({ ...document, components: [...document.components, ...labels] });
  return blocks.map(({ name, pins }) => [
    name.toLowerCase(),
    { nodes: pins.map((_, index) => nodes[`${name} ${index}`]?.["net"] ?? ""), value: "" },
  ]);
}

/** How the parts and nodes of a drawing are found in a netlist. */
interface Comparison {
  /** Nodes and parts that are not the same, in words. */
  different: string[];
  /** By name, the values that are not the same. */
  values: Map<string, { drawn: string; written: string }>;
  /** The parts that the drawing does not have. */
  undrawn: string[];
  /** From the nodes of the drawing to those of the netlist. */
  names: Map<string, string>;
}

function compareAll(drawing: Drawing, netlist: string): Comparison {
  const { document } = drawing;
  const drawn = elements(generateNetlist(document).text);
  for (const [name, element] of blockElements(drawing)) drawn.set(name, element);
  const written = elements(netlist);
  // Nodes without a label may have another name, but always the same one.
  const names = new Map(document.components.filter(({ kind }) => kind === "label").map(({ name }) => [name, name]));
  names.set("0", "0");
  const different: string[] = [];
  const values: Comparison["values"] = new Map();
  for (const [name, a] of drawn) {
    const b = written.get(name);
    if (!b) {
      different.push(`${name} is only in the drawing`);
      continue;
    }
    // The drawing leaves out what follows a value, such as `ic=0`.
    if (!`${b.value} `.startsWith(`${a.value} `)) values.set(name, { drawn: a.value, written: b.value });
    different.push(...compareNodes(name, a, b, names));
  }
  return { different, values, undrawn: [...written.keys()].filter((name) => !drawn.has(name)), names };
}

function compareNodes(name: string, drawn: Element, written: Element, names: Map<string, string>): string[] {
  const problems: string[] = [];
  drawn.nodes.forEach((node, index) => {
    const other = written.nodes[index] ?? "";
    const known = names.get(node) ?? ([...names.values()].includes(other) ? "another node" : other);
    names.set(node, known);
    if (known !== other) problems.push(`${name}: node ${node} is ${known} and not ${other}`);
  });
  return problems;
}

/** What differs, in words; empty if the two are the same circuit. */
export function differences(drawing: Drawing, netlist: string): string[] {
  const { different, values, undrawn } = compareAll(drawing, netlist);
  const others = [...values].map(([name, { drawn, written }]) => `${name}: ${drawn} is not ${written}`);
  return [...different, ...others, ...undrawn.map((name) => `${name} is only in the netlist`)];
}

export interface Fit {
  /** From the nodes of the drawing to those of the netlist. */
  names: ReadonlyMap<string, string>;
  /** The nodes of each block, by its name. */
  blocks: ReadonlyMap<string, readonly string[]>;
  /** The parts of the netlist that the drawing does not have. */
  undrawn: string[];
  /** By name, what the netlist has where the drawing has another value. */
  values: ReadonlyMap<string, string>;
}

/** How a drawing shows a netlist whose values may be other ones, or `null` if it is another circuit. */
export function fitOf(drawing: Drawing, netlist: string): Fit | null {
  const { different, undrawn, names, values } = compareAll(drawing, netlist);
  if (different.length > 0) return null;
  const written = elements(netlist);
  return {
    ...{ names, undrawn },
    blocks: new Map(drawing.blocks.map(({ name }) => [name, written.get(name.toLowerCase())?.nodes ?? []])),
    values: new Map([...values].map(([name, { written }]) => [name, written])),
  };
}
