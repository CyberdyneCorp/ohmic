/** Statements that the buttons below the sheet add, made for the drawing at hand. */

import type { SchematicComponent, SchematicDocument } from "../../contracts";
import { definitionOf, isElement } from "./catalogue";
import { elementName } from "./names";
import { type Circuit, probedSignals, readCircuit } from "./netlist";
import { cleaned, parseNumber, valueOf } from "./values";

export interface Suggestion {
  title: string;
  /** One or more lines, or `null` while the drawing has nothing that they could name. */
  statement: string | null;
  /** What the drawing needs first. */
  needs: string;
}

export function suggestAnalyses(document: SchematicDocument): Suggestion[] {
  const always = (title: string, statement: string) => ({ title, statement, needs: "" });
  return [
    always("Operating point", ".op"),
    always("Transient", ".tran 1u 5m"),
    always("AC sweep", ".ac dec 50 10 1meg"),
    { title: "DC sweep", statement: sweep(document), needs: "Needs a source in the drawing" },
    {
      title: "Distortion",
      statement: distortion(document),
      needs: "Needs a net besides ground in the drawing",
    },
  ];
}

const isSource = ({ kind }: SchematicComponent): boolean =>
  kind === "voltage-source" || kind === "current-source";

function sweep({ components }: SchematicDocument): string | null {
  const source = components.find(isSource);
  if (!source) return null;
  const range = source.kind === "voltage-source" ? "0 5 50m" : "0 5m 50u";
  return `.dc ${elementName(source)} ${range}`;
}

function distortion(document: SchematicDocument): string | null {
  const signal = outputOf(readCircuit(document));
  if (signal === null) return null;
  const frequency = frequencyOf(document);
  const four = `.four ${frequency} ${signal}`;
  if (/^\s*\.tran\b/im.test(document.directives)) return four;
  // The numbers come from a transient analysis: here five periods with 200 steps each.
  const hertz = parseNumber(frequency) ?? 1000;
  return `.tran ${seconds(1 / (200 * hertz))} ${seconds(5 / hertz)}\n${four}`;
}

const PREFIXES = ["", "m", "u", "n", "p", "f"];

/** Such as `5u`. */
function seconds(value: number): string {
  let index = 0;
  let scaled = Number(value.toPrecision(3));
  for (; scaled < 1 && index < PREFIXES.length - 1; index++) {
    scaled = Number((scaled * 1000).toPrecision(3));
  }
  return `${scaled}${PREFIXES[index]}`;
}

/** The voltage that is most likely the output: `out`, else what a probe, a label or an op-amp names. */
function outputOf(circuit: Circuit): string | null {
  const names = circuit.nets
    .filter(({ pins }) => pins.some(({ component }) => isElement(component.kind)))
    .map((net) => circuit.names.get(net) ?? "")
    .filter((name) => name !== "0");
  if (names.includes("out")) return "v(out)";
  const probed = probedSignals(circuit).findLast((signal) =>
    names.some((name) => signal === `v(${name})`),
  );
  if (probed) return probed;
  const nodeOf = (kind: string, pin: string) =>
    circuit.document.components
      .filter((component) => component.kind === kind)
      .map(({ id }) => circuit.nodes[id]?.[pin] ?? "")
      .findLast((name) => names.includes(name));
  const labelPin = definitionOf("label").pins[0]?.name ?? "";
  const name = nodeOf("label", labelPin) ?? nodeOf("opamp", "out") ?? names.at(-1);
  return name === undefined ? null : `v(${name})`;
}

/** The frequency of the first sine source, as it was typed. */
function frequencyOf({ components }: SchematicDocument): string {
  for (const component of components.filter(isSource)) {
    const { parameters } = definitionOf(component.kind);
    const parameter = parameters.find(({ key }) => key === "frequency");
    if (component.values["wave"] !== "sine" || !parameter) continue;
    const text = cleaned(valueOf(component, parameter));
    if ((parseNumber(text) ?? 0) > 0) return text;
  }
  return "1k";
}
