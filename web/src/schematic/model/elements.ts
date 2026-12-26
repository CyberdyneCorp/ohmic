/** The statements of each kind of component. */

import type { SchematicComponent } from "../../contracts";
import { definitionOf } from "./catalogue";
import { CARDS, OPAMP } from "./models";
import { elementName } from "./names";
import { cleaned, isExpression, parseNumber, valueOf } from "./values";

/** Below this, a part of a potentiometer would short its neighbours. */
const LEAST_RESISTANCE = 1e-3;

/** Collects the parts of a netlist. Equal models are written once. */
export class Statements {
  readonly #elements: string[] = [];
  readonly #owners: string[] = [];
  readonly #models = new Map<string, { name: string; line: string; owner: string }>();
  readonly #counts = new Map<string, number>();
  #opamp = false;

  add(line: string, component: string): void {
    this.#elements.push(line);
    this.#owners.push(component);
  }

  /** The name of the model of a component. */
  model(component: SchematicComponent): string {
    const own = read(component, "model");
    if (own !== "") return own;
    const { kind } = component;
    const card = CARDS[kind]?.((key) => read(component, key)) ?? "";
    const known = this.#models.get(`${kind} ${card}`);
    if (known) return known.name;
    const count = (this.#counts.get(kind) ?? 0) + 1;
    this.#counts.set(kind, count);
    const name = `${kind}_${count}`;
    this.#models.set(`${kind} ${card}`, { name, line: `.model ${name} ${card}`, owner: component.id });
    return name;
  }

  useOpamp(): void {
    this.#opamp = true;
  }

  lines(): string[] {
    const models = [...this.#models.values()].map(({ line }) => line);
    return [...this.#elements, ...models, ...(this.#opamp ? [OPAMP] : [])];
  }

  /** The component of each line, up to those that belong to none. */
  origins(): string[] {
    return [...this.#owners, ...[...this.#models.values()].map(({ owner }) => owner)];
  }
}

function read(component: SchematicComponent, key: string): string {
  const parameter = definitionOf(component.kind).parameters.find((one) => one.key === key);
  return parameter ? cleaned(valueOf(component, parameter)) : "";
}

/** `node` gives the name of the node at a pin. */
export function addStatements(
  to: Statements,
  component: SchematicComponent,
  node: (pin: string) => string,
): void {
  const { kind } = component;
  const { prefix, pins } = definitionOf(kind);
  if (prefix === "") return;
  const name = elementName(component);
  const nodes = pins.map((pin) => node(pin.name)).join(" ");
  const value = (key: string) => read(component, key);
  const add = (line: string) => to.add(line.trimEnd(), component.id);
  switch (kind) {
    case "resistor":
      return void add(`${name} ${nodes} ${value("value")}`);
    case "capacitor":
    case "inductor":
      return void add(`${name} ${nodes} ${value("value")}${initial(value("ic"))}`);
    case "potentiometer":
      for (const line of potentiometer(name, node, value)) add(line);
      return;
    case "transformer":
      add(`L${name}p ${node("p1")} ${node("p2")} ${value("primary")}`);
      add(`L${name}s ${node("s1")} ${node("s2")} ${value("secondary")}`);
      return void add(`${name} L${name}p L${name}s ${value("coupling")}`);
    case "voltage-source":
    case "current-source":
      return void add(`${name} ${nodes} ${sourceValue(value)}`);
    case "opamp":
      to.useOpamp();
      return void add(`${name} ${nodes} opamp ${opampValues(value)}`);
    case "nmos":
    case "pmos":
      // The body is connected to the source, as in single transistors.
      add(`${name} ${nodes} ${node("s")} ${to.model(component)} w=${value("w")} l=${value("l")}`);
      return;
    default:
      return void add(`${name} ${nodes} ${to.model(component)}`);
  }
}

const initial = (value: string): string => (value === "" ? "" : ` ic=${value}`);

function potentiometer(
  name: string,
  node: (pin: string) => string,
  value: (key: string) => string,
): string[] {
  const share = Math.min(Math.max(parseNumber(value("position")) ?? 50, 0), 100) / 100;
  const part = (of: number): string => {
    const total = value("value");
    const known = parseNumber(total);
    if (known !== null)
      return String(Number(Math.max(known * of, LEAST_RESISTANCE).toPrecision(6)));
    const inner = isExpression(total) ? total.slice(1, -1) : total;
    return `{max((${inner})*${Number(of.toPrecision(6))}, ${LEAST_RESISTANCE})}`;
  };
  return [
    `${name}a ${node("a")} ${node("wiper")} ${part(share)}`,
    `${name}b ${node("wiper")} ${node("b")} ${part(1 - share)}`,
  ];
}

const PULSE = ["low", "high", "delay", "rise", "fall", "width", "period"];

function waveform(value: (key: string) => string): string {
  switch (value("wave")) {
    case "sine":
      return `sin(${value("offset")} ${value("amplitude")} ${value("frequency")})`;
    case "pulse":
      return `pulse(${PULSE.map(value).join(" ")})`;
    case "pwl":
      return `pwl(${value("points")})`;
    case "custom":
      return value("custom");
    default:
      return `dc ${value("value")}`;
  }
}

function sourceValue(value: (key: string) => string): string {
  const ac = value("ac");
  return ac === "" ? waveform(value) : `${waveform(value)} ac ${ac}`;
}

const opampValues = (value: (key: string) => string): string =>
  ["gain", "gbw", "slew", "vp", "vn", "rout"].map((key) => `${key}=${value(key)}`).join(" ");
