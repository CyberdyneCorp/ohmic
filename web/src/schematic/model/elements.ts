/** The statements of each kind of component. */

import { lowerName } from "./case";
import type { SchematicComponent } from "../../contracts";
import { shapeOf, statementOf } from "./block";
import { definitionOf, isElement } from "./catalogue";
import { delayText, GATES_FILE, GATES_TEXT, gateModule } from "./gates";
import { bitNames, LEVELS, sourceOf } from "./logic";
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
  readonly #taken: ReadonlySet<string>;
  #opamp = false;
  /** The text of each file that the netlist reads. */
  readonly #files = new Map<string, string>();
  readonly #isRead: (file: string) => boolean;

  /** `directives` may have models, whose names are not given again, and may read files. */
  constructor(directives = "") {
    const cards = directives.matchAll(/^\s*\.model\s+([^\s(]+)/gim);
    this.#taken = new Set([...cards].map(([, name = ""]) => lowerName(name)));
    const read = new Set(filesIn(directives));
    this.#isRead = (file) => read.has(file);
  }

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
    let count = (this.#counts.get(kind) ?? 0) + 1;
    while (this.#taken.has(`${kind}_${count}`)) count++;
    this.#counts.set(kind, count);
    const name = `${kind}_${count}`;
    this.#models.set(`${kind} ${card}`, { name, line: `.model ${name} ${card}`, owner: component.id });
    return name;
  }

  useFile(name: string, text: string): void {
    this.#files.set(name, text);
  }

  get files(): Record<string, string> {
    return Object.fromEntries(this.#files);
  }

  useOpamp(): void {
    this.#opamp = true;
  }

  lines(): string[] {
    const models = [...this.#models.values()].map(({ line }) => line);
    const files = [...this.#files.keys()].filter((name) => !this.#isRead(name)).map((name) => `.hdl "${name}"`);
    return [...this.#elements, ...models, ...files, ...(this.#opamp ? [OPAMP] : [])];
  }

  /** The component of each line, up to those that belong to none. */
  origins(): string[] {
    return [...this.#owners, ...[...this.#models.values()].map(({ owner }) => owner)];
  }
}

/** The files that `.hdl` lines name. */
export const filesIn = (directives: string): string[] =>
  [...directives.matchAll(HDL)].map(([, quoted, bare]) => quoted ?? bare ?? "");

const HDL = /^[ \t]*\.hdl[ \t]+(?:"([^"\n]+)"|([^\s"]+))[ \t]*$/gim;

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
  if (!isElement(kind)) return;
  const { pins } = shapeOf(component);
  const name = elementName(component);
  const nodes = pins.map(({ name: pin, width = 1 }) => bitNames(node(pin), width).join(" ")).join(" ");
  const value = (key: string) => read(component, key);
  const add = (line: string) => to.add(line.trimEnd(), component.id);
  const module = gateModule(kind);
  if (module) {
    to.useFile(GATES_FILE, GATES_TEXT);
    return add(`${name} ${nodes} ${words(module, gateValues(value), levels(value))}`);
  }
  switch (kind) {
    case "resistor":
      return void add(`${name} ${nodes} ${words(value("value"), value("more"))}`);
    case "capacitor":
    case "inductor":
      return void add(`${name} ${nodes} ${words(value("value"), assigned("ic", value("ic")), value("more"))}`);
    case "potentiometer":
      for (const line of potentiometer(name, node, value)) add(line);
      return;
    case "transformer":
      return void windingLines(component, node, value).forEach(add);
    case "voltage-source":
    case "current-source":
      return void add(`${name} ${nodes} ${sourceValue(value)}`);
    case "opamp":
      to.useOpamp();
      return void add(`${name} ${nodes} opamp ${opampValues(value)}`);
    case "nmos":
    case "pmos":
      // The body is connected to the source, as in single transistors.
      return void add(`${name} ${nodes} ${node("s")} ${to.model(component)} ${channel(value)}`);
    case "nmos-body":
    case "pmos-body":
      return void add(`${name} ${nodes} ${to.model(component)} ${channel(value)}`);
    case "block":
      return void add(`${name} ${statementOf(component, node)}`);
    case "module": {
      const { file, text } = sourceOf(component);
      to.useFile(file, text);
      return void add(`${name} ${nodes} ${words(value("module"), levels(value), value("more"))}`);
    }
    default:
      return void add(`${name} ${nodes} ${words(to.model(component), value("more"))}`);
  }
}

const words = (...all: string[]): string => all.filter((word) => word !== "").join(" ");

const assigned = (key: string, value: string): string => (value === "" ? "" : `${key}=${value}`);

/** The voltages of a digital part, where they are not the usual ones. */
const levels = (value: (key: string) => string): string =>
  words(...Object.entries(LEVELS).map(([key, usual]) => (value(key) === usual ? "" : assigned(key, value(key)))));

const gateValues = (value: (key: string) => string): string =>
  words(assigned("delay", delayText(value("delay"))), value("start") === "1" ? "start=1" : "");

/** The size of a MOSFET. Without one, that of its own model counts. */
const channel = (value: (key: string) => string): string =>
  words(assigned("w", value("w")), assigned("l", value("l")), value("more"));

/** The names of the two inductors of a transformer. */
export function windingsOf(component: SchematicComponent): [string, string] {
  const name = elementName(component);
  return [read(component, "first") || `L${name}p`, read(component, "second") || `L${name}s`];
}

function windingLines(
  component: SchematicComponent,
  node: (pin: string) => string,
  value: (key: string) => string,
): string[] {
  const [first, second] = windingsOf(component);
  return [
    `${first} ${node("p1")} ${node("p2")} ${value("primary")}`,
    `${second} ${node("s1")} ${node("s2")} ${value("secondary")}`,
    `${elementName(component)} ${first} ${second} ${value("coupling")}`,
  ];
}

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
