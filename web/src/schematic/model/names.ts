/**
 * Node names that a reader recognises and that stay the same while the drawing
 * grows: ground is `0`, a label gives its name, and any other net is called
 * after its most telling pin, such as `x1_out`, `q1_c` or `r1_b`.
 */

import { lowerName } from "./case";
import type { SchematicComponent } from "../../contracts";
import { definitionOf, isElement } from "./catalogue";
import { isBus, isGroundName, type Net, widthOf } from "./connectivity";
import type { PlacedPin } from "./geometry";
import { bitNames } from "./logic";

/** Pins that name a net, the most telling first. Then any other pin. */
const TELLING = ["x_out", "n_y", "n_q", "v_plus", "v_minus", "q_c", "m_d", "j_d", "q_e", "m_s", "j_s"];

/** Whether the simulator reads it as one word, wherever it stands. */
export const isWord = (name: string): boolean => /^(?!.*\/\/)[^\s,;()={}'"*]+$/.test(name);

export const isNodeName = (name: string): boolean => isWord(name.trim());

/** The element name as netlist and node names have it. */
export const elementName = ({ name }: SchematicComponent): string =>
  name.trim().replace(/[\s,;()={}'"*]|\/(?=\/)/g, "_") || "_";

function rank({ component, pin }: PlacedPin): number {
  const place = TELLING.indexOf(`${definitionOf(component.kind).prefix.toLowerCase()}_${pin}`);
  return place < 0 ? TELLING.length : place;
}

export const labelsOf = ({ pins }: Net): SchematicComponent[] =>
  pins.map(({ component }) => component).filter(({ kind }) => kind === "label");

function ownName(net: Net): string {
  const labels = labelsOf(net).map(({ name }) => name.trim());
  const grounded = net.pins.some(({ component }) => component.kind === "ground");
  if (grounded || labels.some(isGroundName)) return "0";
  const label = labels.find(isNodeName);
  if (label) return lowerName(label);
  const pins = net.pins.filter(({ component }) => isElement(component.kind));
  const [best] = pins.sort((a, b) => rank(a) - rank(b));
  return best ? lowerName(`${elementName(best.component)}_${best.pin}`) : "";
}

/** `wanted`, or that with a number when it is in `used`, where the name is added. */
export function freeName(wanted: string, used: Set<string>): string {
  let name = wanted;
  for (let count = 2; used.has(name); count++) name = `${wanted}_${count}`;
  used.add(name);
  return name;
}

/** A name for every net; empty for those that have no element. */
export function nameNets(nets: Net[]): Map<Net, string> {
  const names = new Map<Net, string>();
  const used = new Set<string>();
  const give = (net: Net) => {
    const wanted = ownName(net);
    names.set(net, wanted === "" ? "" : freeName(wanted, used));
  };
  const reserve = (net: Net) => {
    if (isBus(net)) for (const bit of bitNames(names.get(net) ?? "", widthOf(net))) used.add(bit);
  };
  const [labelled, others] = [true, false].map((is) => nets.filter((net) => labelsOf(net).length > 0 === is));
  // Labels first: a pin name that somebody also uses as a label gives way. A label can
  // also mean a bit of a bus, and other nets must not get such a name.
  labelled?.forEach(give);
  labelled?.forEach(reserve);
  for (const net of (others ?? []).sort((a, b) => Number(isBus(b)) - Number(isBus(a)))) {
    give(net);
    reserve(net);
  }
  return names;
}
