/** Turns a drawing into a netlist and says what is wrong with the drawing. */

import { lowerName } from "./case";
import type {
  GeneratedNetlist,
  SchematicComponent,
  SchematicDocument,
  SchematicProblem,
} from "../../contracts";
import { shapeOf } from "./block";
import { isElement } from "./catalogue";
import { findProblems } from "./checks";
import { findNets, isBus, type Net, widthOf } from "./connectivity";
import { addStatements, Statements } from "./elements";
import { keyOf, type PlacedPin, pinsOf } from "./geometry";
import { bitNames } from "./logic";
import { elementName, freeName, nameNets } from "./names";

/** A drawing with the nets and names that its netlist has. */
export interface Circuit {
  document: SchematicDocument;
  nets: Net[];
  names: Map<Net, string>;
  /** By component and pin. */
  nodes: Record<string, Record<string, string>>;
  /** How many bits the buses have, by the name of their net. */
  buses: ReadonlyMap<string, number>;
  probes: CurrentProbe[];
}

/** A current probe and the pin that it watches. */
export interface CurrentProbe {
  probe: SchematicComponent;
  target: PlacedPin | null;
  /** Such as `i(v_r1)`; empty without a target. */
  signal: string;
  /** The source of 0 V that measures, unless the part is measured itself. */
  source: string | null;
}

export function readCircuit(document: SchematicDocument): Circuit {
  const nets = findNets(document);
  const names = nameNets(nets);
  // Without a prototype: ids come from files and links, and one may be `__proto__`.
  const nodes: Circuit["nodes"] = Object.create(null);
  for (const net of nets) {
    for (const { component, pin } of net.pins) {
      (nodes[component.id] ??= {})[pin] = names.get(net) ?? "";
    }
  }
  const buses = new Map(nets.filter(isBus).map((net) => [names.get(net) ?? "", widthOf(net)]));
  return { document, nets, names, nodes, buses, probes: findCurrentProbes(document) };
}

function findCurrentProbes({ components }: SchematicDocument): CurrentProbe[] {
  const pins = components.filter(({ kind }) => isElement(kind)).flatMap(pinsOf);
  return components
    .filter(({ kind }) => kind === "current-probe")
    .map((probe) => {
      const here = pins.filter(({ at }) => keyOf(at) === keyOf(probe.at));
      // With two parts at one place it would be unclear which one is meant.
      const target = here.length === 1 ? (here[0] ?? null) : null;
      const { signal, source } = target
        ? measuredBy(target.component, target.pin)
        : { signal: "", source: null };
      return { probe, target, signal, source };
    });
}

/** What gives the current into a pin. */
export function measuredBy(
  component: SchematicComponent,
  pin: string,
): Pick<CurrentProbe, "signal" | "source"> {
  const { kind } = component;
  const { pins } = shapeOf(component);
  const name = lowerName(elementName(component));
  const isFirst = pins[0]?.name === pin;
  // The simulator knows these currents without help.
  if (isFirst && (kind === "voltage-source" || kind === "inductor")) {
    return { signal: `i(${name})`, source: null };
  }
  const twoPins = pins.length === 2;
  const source = twoPins && isFirst ? `V_${name}` : `V_${name}_${pin}`;
  return { signal: `i(${lowerName(source)})`, source };
}

/** What probes show, without repetitions and in the order of the drawing. */
export function probedSignals({ document, nodes, buses, probes }: Circuit): string[] {
  const signals = document.components.flatMap((component) => {
    if (component.kind === "current-probe") {
      return probes.find(({ probe }) => probe === component)?.signal ?? "";
    }
    const node = component.kind === "voltage-probe" ? (nodes[component.id]?.["tip"] ?? "") : "";
    if (node === "" || node === "0") return [];
    return bitNames(node, buses.get(node) ?? 1).map((bit) => `v(${bit})`);
  });
  return [...new Set(signals.filter((signal) => signal !== ""))];
}

export function generateNetlist(document: SchematicDocument): GeneratedNetlist {
  return netlistOf(readCircuit(document));
}

export function netlistOf(circuit: Circuit): GeneratedNetlist {
  const { document, nodes } = circuit;
  const problems: SchematicProblem[] = findProblems(circuit);
  const statements = new Statements(document.directives);
  const measured = new Map<string, string>();
  const used = new Set(circuit.names.values());
  for (const { source, target } of circuit.probes) {
    if (!source || !target) continue;
    const { component, pin } = target;
    const key = `${component.id} ${pin}`;
    if (measured.has(key)) continue;
    const inner = freeName(lowerName(`${elementName(component)}_${pin}_i`), used);
    measured.set(key, inner);
    statements.add(`${source} ${nodes[component.id]?.[pin] ?? ""} ${inner} 0`, component.id);
  }
  for (const component of document.components) {
    const node = (pin: string) =>
      measured.get(`${component.id} ${pin}`) ?? nodes[component.id]?.[pin] ?? "";
    addStatements(statements, component, node);
  }
  const probed = probedSignals(circuit);
  const save = probed.length > 0 ? [`.save ${probed.join(" ")}`] : [];
  const directives = document.directives.trim();
  const settings = directives === "" ? save : [directives, ...save];
  const title = document.title.replace(/\s+/g, " ").trim() || "Untitled circuit";
  const text = [title, "", ...statements.lines(), "", ...settings, ".end", ""].join("\n");
  // The title and an empty line stand before the elements.
  return { text, files: statements.files, nodes, origins: [null, null, ...statements.origins()], problems };
}
