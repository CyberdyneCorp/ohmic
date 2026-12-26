/** Compares a drawing with the netlist beside it, so that neither changes alone. */

import { generateNetlist, readCircuit } from "../../../src/schematic/model/netlist.ts";
import type { Drawing } from "./picture.ts";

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
  const count = NODES[letter];
  if (count === undefined) throw new Error(`cannot compare \`${statement}\``);
  const rest = words.slice(count + 1).join(" ").replace(/^dc /, "");
  return [words[0] ?? "", { nodes: words.slice(1, count + 1), value: WITH_VALUE.includes(letter) ? rest : "" }];
}

function elements(netlist: string): Map<string, Element> {
  return new Map(statements(netlist).filter((line) => /^[a-z]/.test(line)).map(readElement));
}

/** The blocks of a drawing as elements: invisible labels find out where their pins are connected. */
function blockElements({ document, blocks }: Drawing): [string, Element][] {
  const labels = blocks.flatMap(({ name, pins }) =>
    pins.map(([x, y], index) => ({
      ...{ id: `${name} ${index}`, kind: "label" as const, name: `${name}_pin_${index}`, at: { x, y } },
      ...{ rotation: 0 as const, mirrored: false, values: {} },
    })),
  );
  const { nodes } = readCircuit({ ...document, components: [...document.components, ...labels] });
  return blocks.map(({ name, pins }) => [
    name.toLowerCase(),
    { nodes: pins.map((_, index) => nodes[`${name} ${index}`]?.["net"] ?? ""), value: "" },
  ]);
}

/** What differs, in words; empty if the two are the same circuit. */
export function differences(drawing: Drawing, netlist: string): string[] {
  const { document } = drawing;
  const drawn = elements(generateNetlist(document).text);
  for (const [name, element] of blockElements(drawing)) drawn.set(name, element);
  const written = elements(netlist);
  const problems: string[] = [];
  // Nodes without a label may have another name, but always the same one.
  const names = new Map(document.components.filter(({ kind }) => kind === "label").map(({ name }) => [name, name]));
  names.set("0", "0");
  for (const name of new Set([...drawn.keys(), ...written.keys()])) {
    const [a, b] = [drawn.get(name), written.get(name)];
    if (!a || !b) problems.push(`${name} is only in the ${a ? "drawing" : "netlist"}`);
    else problems.push(...compare(name, a, b, names));
  }
  return problems;
}

function compare(name: string, drawn: Element, written: Element, names: Map<string, string>): string[] {
  // The drawing leaves out what follows a value, such as `ic=0`.
  const isSame = `${written.value} `.startsWith(`${drawn.value} `);
  const problems = isSame ? [] : [`${name}: ${drawn.value} is not ${written.value}`];
  drawn.nodes.forEach((node, index) => {
    const other = written.nodes[index] ?? "";
    const known = names.get(node) ?? ([...names.values()].includes(other) ? "another node" : other);
    names.set(node, known);
    if (known !== other) problems.push(`${name}: node ${node} is ${known} and not ${other}`);
  });
  return problems;
}
