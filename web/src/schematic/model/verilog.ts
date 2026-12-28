/**
 * The modules of a Verilog text and their ports, which become the pins of a
 * part. Only the heads of modules and declarations of ports are read. The
 * simulator reads the rest, and tells what is wrong there.
 */

import { wholeNumber } from "./arithmetic";

export interface Port {
  name: string;
  isOutput: boolean;
  width: number;
}

export interface Module {
  name: string;
  /** In the order in which a statement counts them. */
  ports: Port[];
}

/** A text that says why the ports of a module are not known. */
export class PortError extends Error {}

/** As the simulator counts bits. */
const WIDEST = 64;

interface Draft {
  name: string;
  parameters: string;
  ports: string;
  body: string;
}

/** Without comments, strings and attributes. */
const bareText = (source: string): string =>
  source
    .replace(/"(?:[^"\\\n]|\\.)*"|\/\/[^\n]*|\/\*[^]*?\*\//g, (found) => (found.startsWith('"') ? '""' : " "))
    .replace(/\(\*(?!\s*\))[^]*?\*\)/g, " ");

const CONDITION = /(`(?:ifdef|ifndef|elsif)\s+\w+|`(?:else|endif)\b)/;
/** Macros in macros, which could go on for ever. */
const DEEPEST = 20;

/** With the texts of simple macros in their places, and only the branches of `ifdef that count. */
function plainText(source: string): string {
  const macros = new Map<string, string>();
  const expand = (text: string, depth = 0): string =>
    text.replace(/`(\w+)/g, (whole, used: string) => {
      const macro = macros.get(used);
      return macro === undefined || depth > DEEPEST ? whole : expand(macro, depth + 1);
    });
  const readLine = (line: string): string => {
    const [, command, name = "", text = ""] = /^\s*`(define|undef)\s+(\w+)\b(?!\()\s*(.*)$/.exec(line) ?? [];
    if (command === "define") macros.set(name, text.trim());
    if (command === "undef") macros.delete(name);
    return /^\s*`(define|undef|timescale|default_nettype|include|resetall|celldefine|endcelldefine)\b/.test(line) ? "" : expand(line);
  };
  // For each open condition, whether the present branch counts, and whether one did.
  const branches: { isOn: boolean; wasOn: boolean }[] = [];
  const isRead = () => branches.every(({ isOn }) => isOn);
  return bareText(source)
    .split(CONDITION)
    .map((piece) => {
      const [, command, name = ""] = /^`(ifdef|ifndef|elsif|else|endif)\b\s*(\w*)$/.exec(piece) ?? [];
      if (!command) return isRead() ? piece.split("\n").map(readLine).join("\n") : "";
      const wasOn = command.startsWith("if") ? false : (branches.pop()?.wasOn ?? false);
      if (command === "endif") return " ";
      const isTrue = command === "else" || macros.has(name) !== (command === "ifndef");
      branches.push({ isOn: isTrue && !wasOn, wasOn: isTrue || wasOn });
      return " ";
    })
    .join("");
}

/** What stands in the brackets at `start`, and where it goes on behind them. */
function bracketed(text: string, start: number): [inside: string, end: number] | null {
  let depth = 0;
  for (let at = start; at < text.length; at++) {
    if (text[at] === "(") depth++;
    if (text[at] === ")" && --depth === 0) return [text.slice(start + 1, at), at + 1];
  }
  return null;
}

function draftsOf(source: string): Draft[] {
  const text = plainText(source);
  return [...text.matchAll(/\bmodule\s+(?:automatic\s+|static\s+)?([a-z_][\w$]*)\s*(?:import\b[^;]*;\s*)*/gi)].map((found) => {
    let at = found.index + found[0].length;
    const take = () => {
      while (/\s/.test(text[at] ?? "")) at++;
      const [inside, end] = (text[at] === "(" && bracketed(text, at)) || ["", at];
      at = end;
      return inside;
    };
    let parameters = "";
    if (text[at] === "#") {
      at++;
      parameters = take();
    }
    const ports = take();
    const [whole = ""] = text.slice(at).split(/\bendmodule\b/, 1);
    // Functions and tasks have inputs of their own.
    const body = whole.replace(/\b(function|task)\b[^]*?\bend\1\b/g, " ");
    return { name: found[1] ?? "", parameters, ports, body };
  });
}

export const modulesIn = (source: string): string[] => draftsOf(source).map(({ name }) => name);

/** At commas that stand in no brackets. */
function listed(text: string): string[] {
  const parts: string[] = [];
  let [depth, start] = [0, 0];
  [...text].forEach((letter, at) => {
    if (/[([{]/.test(letter)) depth++;
    if (/[)\]}]/.test(letter)) depth--;
    if (letter !== "," || depth !== 0) return;
    parts.push(text.slice(start, at));
    start = at + 1;
  });
  return [...parts, text.slice(start)].map((part) => part.trim()).filter((part) => part !== "");
}

/** Values of parameters at an element, by their names in lower case; `null` if only the simulator can tell one. */
export type Given = ReadonlyMap<string, number | null>;

/** The numbers of the parameters, those at the element first. */
function parametersOf({ parameters, body }: Draft, given: Given): Map<string, number> {
  const names = new Map<string, number>();
  const add = (declaration: string, isFixed: boolean) => {
    const [, name = "", value = ""] = /([a-z_][\w$]*)\s*=([^]*)$/i.exec(declaration) ?? [];
    const own = isFixed ? undefined : given.get(name.toLowerCase());
    const number = own === undefined ? wholeNumber(value, names) : own;
    if (number !== null) names.set(name, number);
  };
  for (const one of listed(parameters)) add(one, /^localparam\b/.test(one));
  for (const [, word, list = ""] of body.matchAll(/\b(parameter|localparam)\b([^;]*);/g)) {
    for (const one of listed(list)) add(one, word === "localparam");
  }
  return names;
}

const DECLARATION =
  /^(?:(input|output|inout)\b)?\s*((?:(?:wire|reg|logic|bit|signed|unsigned|integer|int|byte|shortint|longint|var|tri|electrical)\b\s*)*)(?:\[([^\]:]+):([^\]:]+)\])?\s*([a-z_][\w$]*)\s*(=[^]*)?$/i;

/** Reads declarations such as `output reg [3:0] q`, where names after a comma share what is before. */
function declared(list: string, names: ReadonlyMap<string, number>, module: string): Port[] {
  let [isOutput, width] = [false, 1];
  return listed(list).map((text) => {
    const [, direction, type = "", from, to, name] = DECLARATION.exec(text.replace(/\s+/g, " ")) ?? [];
    if (name === undefined) throw new PortError(`the port "${text}" of ${module} cannot be read here`);
    if (direction) isOutput = direction.toLowerCase() !== "input";
    if (from !== undefined && to !== undefined) width = widthOf(from, to, names, name);
    else if (direction || type) width = widthOfType(type);
    return { name, isOutput, width };
  });
}

const WHOLE_NUMBERS: Record<string, number> = { byte: 8, shortint: 16, int: 32, integer: 32, longint: 64 };

/** The bits of a port without a range. */
const widthOfType = (type: string): number =>
  type.split(/\s+/).reduce((width, word) => WHOLE_NUMBERS[word] ?? width, 1);

function widthOf(from: string, to: string, names: ReadonlyMap<string, number>, port: string): number {
  const [first, last] = [wholeNumber(from, names), wholeNumber(to, names)];
  if (first === null || last === null) {
    throw new PortError(`how many bits ${port} has cannot be told from [${from}:${to}]`);
  }
  const width = Math.abs(first - last) + 1;
  if (width > WIDEST) throw new PortError(`${port} has ${width} bits, and a port can have ${WIDEST}`);
  return width;
}

/** Ports whose directions stand in the body: `module m(a, y); input a; output y;`. */
function declaredBelow(draft: Draft, names: ReadonlyMap<string, number>): Port[] {
  const declarations = draft.body.matchAll(/\b((?:input|output|inout)\b[^;]*);/g);
  const known = [...declarations].flatMap(([, list = ""]) => declared(list, names, draft.name));
  return listed(draft.ports).map((name) => {
    const port = known.find((one) => one.name === name);
    if (!port) throw new PortError(`${draft.name} does not say whether ${name} is an input or an output`);
    return port;
  });
}

/** `given` has the values of parameters at the element. Throws a `PortError`. */
export function moduleOf(source: string, name: string, given: Given = new Map()): Module {
  const drafts = draftsOf(source);
  const draft = drafts.find((one) => one.name === name);
  if (!draft) {
    const others = drafts.length > 0 ? `, only ${drafts.map((one) => one.name).join(", ")}` : "";
    throw new PortError(`the source has no module ${name}${others}`);
  }
  const names = parametersOf(draft, given);
  const isBelow = !/\b(input|output|inout)\b/.test(draft.ports);
  const ports = isBelow ? declaredBelow(draft, names) : declared(draft.ports, names, name);
  return { name, ports };
}
