/** What is wrong with a drawing. Values and topology that only need reading. */

import { lowerName } from "./case";
import type { SchematicComponent, SchematicProblem } from "../../contracts";
import { prefixOf, shapeOf } from "./block";
import { definitionOf, isElement } from "./catalogue";
import { windingsOf } from "./elements";
import { isBus, isGroundName, type Net, widthOf } from "./connectivity";
import { delayText, GATES_FILE, GATES_TEXT, gateModule } from "./gates";
import { bitNames, isLogic, logicPins, pairsOf, sourceOf } from "./logic";
import { elementName, isNodeName, isWord, labelsOf } from "./names";
import type { PlacedPin } from "./geometry";
import type { Circuit } from "./netlist";
import { cleaned, doubtAbout, mistakeOf, parametersInUse, parseNumber, valueOf, writeNumber } from "./values";

type Severity = SchematicProblem["severity"];

const problem = (
  severity: Severity,
  message: string,
  component: SchematicComponent | null = null,
  pin?: string,
): SchematicProblem => ({
  severity,
  message,
  component: component?.id ?? null,
  ...(pin === undefined ? {} : { pin }),
});

export function findProblems(circuit: Circuit): SchematicProblem[] {
  const elements = circuit.document.components.filter(({ kind }) => isElement(kind));
  if (elements.length === 0) return [];
  return [
    ...missingGround(circuit, elements),
    ...elements.flatMap(badName),
    ...repeatedNames(circuit, elements),
    ...elements.flatMap(badValues),
    ...elements.flatMap(badLimits),
    ...elements.flatMap(roundedDelay),
    ...badModules(elements),
    ...elements.flatMap((component) => shorted(circuit, component)),
    ...parallelSources(circuit, elements),
    ...openPins(circuit),
    ...badBuses(circuit),
    ...sharedBits(circuit),
    ...badLabels(circuit),
    ...uselessProbes(circuit),
  ];
}

const nodeAt = ({ nodes }: Circuit, { id }: SchematicComponent, pin: string): string =>
  nodes[id]?.[pin] ?? "";

/** Pins that are connected inside a part, so that a voltage has a reference. */
function innerGroups(component: SchematicComponent): string[][] {
  const pins = shapeOf(component).pins.map(({ name }) => name);
  switch (component.kind) {
    case "transformer":
      return [
        ["p1", "p2"],
        ["s1", "s2"],
      ];
    case "switch":
      return [["a", "b"], ["on"], ["ref"]];
    default:
      return [pins];
  }
}

/** The nodes at a pin: one, or those of a bus and of all its bits. */
function nodesAt(circuit: Circuit, component: SchematicComponent, pin: string): string[] {
  const node = nodeAt(circuit, component, pin);
  const width = circuit.buses.get(node) ?? 1;
  return width === 1 ? [node] : [node, ...bitNames(node, width)];
}

function missingGround(circuit: Circuit, elements: SchematicComponent[]): SchematicProblem[] {
  // Digital parts among themselves have no voltages, and a test bench without pins has its own ground inside.
  if (elements.every((component) => isLogic(component.kind) || shapeOf(component).pins.length === 0)) return [];
  const isZero = (net: Net) => circuit.names.get(net) === "0";
  if (!circuit.nets.some(isZero)) {
    return [problem("error", "The circuit has no ground. Put one where the voltage is 0.")];
  }
  const groups = elements.flatMap((component) =>
    innerGroups(component).map((pins) => ({
      component,
      nodes: pins.flatMap((pin) => nodesAt(circuit, component, pin)),
    })),
  );
  const reached = new Set(["0"]);
  const spread = () => {
    const before = reached.size;
    for (const { component, nodes } of groups) {
      // Nobody knows what these connect inside.
      const isOpaque = ["opamp", "block"].includes(component.kind) || isLogic(component.kind);
      if (!nodes.some((node) => reached.has(node)) && !isOpaque) continue;
      for (const node of nodes) reached.add(node);
    }
    return reached.size > before;
  };
  const islands: SchematicProblem[] = [];
  for (;;) {
    while (spread());
    // A single pin is reported as an open one.
    const lost = groups.find(({ nodes }) => nodes.length > 1 && !reached.has(nodes[0] ?? ""));
    if (!lost) return islands;
    const message = `${lost.component.name} and what it is connected to have no way to ground`;
    islands.push(problem("error", message, lost.component));
    for (const node of lost.nodes) reached.add(node);
  }
}

function badName(component: SchematicComponent): SchematicProblem[] {
  const { title } = definitionOf(component.kind);
  const prefix = prefixOf(component);
  const name = component.name.trim();
  const isRight = /^[a-z]/i.test(name) && name.toLowerCase().startsWith(prefix.toLowerCase());
  if (isWord(name) && isRight) return [];
  const message = `${name || title}: the name must start with ${prefix}, then letters and digits`;
  return [problem("error", message, component)];
}

/** Names of all elements that a component becomes. */
function elementNames(component: SchematicComponent): string[] {
  const name = lowerName(elementName(component));
  if (component.kind === "potentiometer") return [`${name}a`, `${name}b`];
  if (component.kind === "transformer") {
    return [name, ...windingsOf(component).map(lowerName)];
  }
  return [name];
}

function repeatedNames(circuit: Circuit, elements: SchematicComponent[]): SchematicProblem[] {
  const used = new Set(circuit.probes.flatMap(({ source }) => source ? lowerName(source) : []));
  return elements.flatMap((component) => {
    const names = elementNames(component);
    const taken = names.some((name) => used.has(name));
    for (const name of names) used.add(name);
    return taken ? [problem("error", `The name ${component.name} is used twice`, component)] : [];
  });
}

function badValues(component: SchematicComponent): SchematicProblem[] {
  return parametersInUse(component).flatMap((parameter) => {
    const text = valueOf(component, parameter);
    const about = `${component.name}: ${parameter.label.toLowerCase()}`;
    const mistake = mistakeOf(component, parameter, text);
    if (mistake) return [problem("error", `${about} ${mistake}`, component)];
    const doubt = doubtAbout(parameter, text);
    return doubt ? [problem("warning", `${about} is ${cleaned(text)}. ${doubt}`, component)] : [];
  });
}

/** An op-amp whose limits are exchanged would have about 0 V at its output, whatever its inputs. */
function badLimits(component: SchematicComponent): SchematicProblem[] {
  if (component.kind !== "opamp") return [];
  const [most, least] = ["vp", "vn"].map((key) => {
    const parameter = definitionOf("opamp").parameters.find((one) => one.key === key);
    return parameter ? parseNumber(valueOf(component, parameter)) : null;
  });
  // What an expression gives is not known here.
  if (most == null || least == null || most > least) return [];
  const message = `${component.name}: the positive limit must be above the negative limit`;
  return [problem("error", message, component)];
}

/** Gates count whole picoseconds, so that a delay of 0.3 ps would be none. */
function roundedDelay(component: SchematicComponent): SchematicProblem[] {
  const delay = definitionOf(component.kind).parameters.find(({ key }) => key === "delay");
  if (!delay || !gateModule(component.kind)) return [];
  const text = valueOf(component, delay);
  const [wanted, given] = [parseNumber(text), Number(delayText(text)) * 1e-12];
  if (wanted === null || Math.abs(given - wanted) <= 1e-9 * wanted) return [];
  return [problem("warning", `${component.name}: the delay becomes ${writeNumber(given)}s, because gates count whole picoseconds`, component)];
}

/** Modules whose pins are not known, and files that would have two texts. */
function badModules(elements: SchematicComponent[]): SchematicProblem[] {
  const texts = new Map<string, string>();
  if (elements.some(({ kind }) => gateModule(kind))) texts.set(GATES_FILE, GATES_TEXT);
  return elements.flatMap((component) => {
    if (component.kind !== "module") return [];
    const { file, text } = sourceOf(component);
    const { mistake } = logicPins(component);
    const other = texts.get(file);
    texts.set(file, other ?? text);
    const more = valueOf(component, definitionOf("module").parameters.find(({ key }) => key === "more")!);
    return [
      ...(mistake === null ? [] : [`${component.name}: ${mistake}`]),
      ...(other === undefined || other === text ? [] : [`${component.name}: the file ${file} has another text at another part`]),
      ...(pairsOf(more) ? [] : [`${component.name}: parameters are pairs such as bits=8`]),
    ].map((message) => problem("error", message, component));
  });
}

/** Pins with different numbers of bits, and what cannot be at a bus at all. */
function badBuses({ nets }: Circuit): SchematicProblem[] {
  return nets.filter(isBus).flatMap((net) => {
    const width = widthOf(net);
    const wide = net.pins.find((pin) => pin.width === width);
    return net.pins.flatMap(({ component, pin, width: own }) => {
      if (component.kind === "current-probe") {
        return [problem("error", "A current probe cannot measure a bus", component)];
      }
      const isBad = isElement(component.kind) ? own !== width : component.kind === "ground";
      if (!isBad) return [];
      const name = isElement(component.kind) ? `${component.name}: pin ${pin}` : "Ground";
      const bits = own === 1 ? "one bit" : `${own} bits`;
      const message = `${name} has ${bits}, and the bus at pin ${wide?.pin} of ${wide?.component.name} has ${width}. A label such as d0 takes the lowest bit of a bus with the label d`;
      return [problem("error", message, component, pin)];
    });
  });
}

/** Buses whose names give a bit of both the same name: bit 13 of `a` and bit 3 of `a1` are `a13`. */
function sharedBits({ nets, names }: Circuit): SchematicProblem[] {
  const owners = new Map<string, string>();
  return nets.filter(isBus).flatMap((net) => {
    const name = names.get(net) ?? "";
    const bits = bitNames(name, widthOf(net));
    const shared = bits.find((bit) => owners.has(bit));
    for (const bit of bits) owners.set(bit, owners.get(bit) ?? name);
    if (shared === undefined) return [];
    const message = `The buses ${owners.get(shared)} and ${name} both have a bit ${shared}. Give one of them another name`;
    return [problem("error", message, labelsOf(net)[0])];
  });
}

function shorted(circuit: Circuit, component: SchematicComponent): SchematicProblem[] {
  const { pins } = shapeOf(component);
  const [first, ...others] = pins.map(({ name }) => nodeAt(circuit, component, name));
  if (others.length === 0 || others.some((node) => node !== first)) return [];
  if (component.kind === "voltage-source") {
    return [problem("error", `${component.name} is shorted: both ends are connected`, component)];
  }
  const message = `${component.name} does nothing: all its pins are connected together`;
  return [problem("warning", message, component)];
}

function parallelSources(circuit: Circuit, elements: SchematicComponent[]): SchematicProblem[] {
  const seen = new Map<string, SchematicComponent>();
  return elements.flatMap((component) => {
    if (component.kind !== "voltage-source") return [];
    const nodes = ["plus", "minus"].map((pin) => nodeAt(circuit, component, pin));
    if (nodes[0] === nodes[1]) return [];
    const key = nodes.sort().join(" ");
    const other = seen.get(key);
    seen.set(key, component);
    const message = `${component.name} and ${other?.name} set the voltage of the same two nodes`;
    return other ? [problem("error", message, component)] : [];
  });
}

/** Digital parts often have outputs that nobody needs. */
function isDigitalOutput({ component, pin }: PlacedPin): boolean {
  if (component.kind === "module") return logicPins(component).pins.some((one) => one.name === pin && one.isOutput);
  return gateModule(component.kind) !== null && /^(y|qn?)$/.test(pin);
}

/** A net with one pin leads nowhere, unless a label or probe names it. */
function openPins({ nets }: Circuit): SchematicProblem[] {
  return nets.flatMap(({ pins }) => {
    const [only, ...others] = pins.filter(({ component }) => component.kind !== "current-probe");
    if (!only || others.length > 0 || !isElement(only.component.kind)) return [];
    const { component, pin } = only;
    if (isDigitalOutput(only)) return [];
    return [problem("warning", `${component.name}: pin ${pin} is open`, component, pin)];
  });
}

function badLabels(circuit: Circuit): SchematicProblem[] {
  return circuit.nets.flatMap((net) => {
    const labels = labelsOf(net);
    const used = circuit.names.get(net) ?? "";
    const bad = labels.filter(({ name }) => !isNodeName(name));
    const ignored = labels.filter(({ name }) => {
      const other = isGroundName(name) ? "0" : lowerName(name.trim());
      return isNodeName(name) && other !== used;
    });
    const lonely = net.pins.every(({ component }) => !isElement(component.kind));
    return [
      ...bad.map((label) =>
        problem("error", `Label "${label.name}": spaces, commas, brackets and quotes cannot be in the name of a node`, label),
      ),
      ...ignored.map((label) =>
        problem("warning", `The node ${used} has a second name, ${label.name}`, label),
      ),
      ...(lonely ? labels : []).map((label) =>
        problem("warning", `Label ${label.name} is not connected to a part`, label),
      ),
    ];
  });
}

function uselessProbes(circuit: Circuit): SchematicProblem[] {
  const currents = circuit.probes
    .filter(({ target }) => target === null)
    .map(({ probe }) =>
      problem("warning", "A current probe must sit on the pin of exactly one part", probe),
    );
  const voltages = circuit.document.components
    .filter((component) => component.kind === "voltage-probe")
    .filter((probe) => nodeAt(circuit, probe, "tip") === "")
    .map((probe) => problem("warning", "A voltage probe touches nothing", probe));
  return [...currents, ...voltages];
}
