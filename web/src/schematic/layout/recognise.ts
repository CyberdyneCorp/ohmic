/**
 * Turns the statement of an element into a part. Parts of the catalogue are
 * tried first; what does not fit them exactly becomes a block, which keeps the
 * statement as it is.
 */

import type { ComponentKind, ElementText, NodeText } from "../../contracts";
import { definitionOf, type Parameter } from "../model/catalogue";
import { mistakeIn } from "../model/values";
import type { OwnCard } from "./cards";
import { digitalPart, type Modules } from "./digital";
import type { Part } from "./plan";
import { blockSides, type NamedPin } from "./pins";
import { firstWord, isKey, wordsOf } from "./words";

type Values = Record<string, string>;

/** Values that the editor wrote into models, by the name of the model. */
export type OwnCards = ReadonlyMap<string, OwnCard>;

const parameterOf = (kind: ComponentKind, key: string): Parameter => {
  const parameter = definitionOf(kind).parameters.find((one) => one.key === key);
  if (!parameter) throw new Error(`a ${kind} has no ${key}`);
  return parameter;
};

const fits = (kind: ComponentKind, key: string, text: string): boolean =>
  text !== "" && !/[=]/.test(text.replace(/\{.*\}/, "")) && mistakeIn(parameterOf(kind, key), text) === null;

/** The text after the nodes, if there is nothing but nodes before it. */
function tailOf({ name, pieces }: ElementText): string | null {
  const [head = "", ...others] = pieces;
  const tail = others.pop() ?? "";
  const isPlain =
    /^[\s(]*$/.test(head.slice(name.length)) && others.every((piece) => /^[\s,()]*$/.test(piece));
  return isPlain ? tail.replace(/^[\s,)]+/, "").trim() : null;
}

const named = (element: ElementText, pins: string[]): Record<string, string> =>
  Object.fromEntries(pins.map((pin, index) => [pin, element.nodes[index]?.name ?? ""]));

export function recognise(element: ElementText, cards: OwnCards, modules: Modules): Part {
  if (/^n/i.test(element.name)) return digitalPart(element, modules) ?? asBlock(element);
  const tail = tailOf(element);
  const found = tail === null ? null : usualPart(element, tail, cards);
  return found ?? asBlock(element);
}

function usualPart(element: ElementText, tail: string, cards: OwnCards): Part | null {
  const letter = element.name.charAt(0).toLowerCase();
  const { length } = element.nodes;
  switch (letter) {
    case "r":
      return length === 2 ? passive("resistor", element, tail) : null;
    case "c":
      return length === 2 ? passive("capacitor", element, tail) : null;
    case "l":
      return length === 2 ? passive("inductor", element, tail) : null;
    case "v":
      return length === 2 ? source("voltage-source", element, tail) : null;
    case "i":
      return length === 2 ? source("current-source", element, tail) : null;
    default:
      return modelledPart(letter, element, tail, cards);
  }
}

function part(kind: ComponentKind, element: ElementText, values: Values): Part {
  const pins = definitionOf(kind).pins.map(({ name }) => name);
  return { kind, name: element.name, values, nodes: named(element, pins) };
}

function passive(kind: "resistor" | "capacitor" | "inductor", element: ElementText, tail: string): Part {
  const [first, rest] = firstWord(tail);
  const hasValue = !isKey(first, rest) && fits(kind, "value", first);
  const [value, more] = hasValue ? [first, rest] : ["", tail];
  const [, start = ""] = /^ic\s*=\s*(\S+)$/i.exec(more) ?? [];
  const hasStart = kind !== "resistor" && fits(kind, "ic", start);
  return part(kind, element, hasStart ? { value, ic: start, more: "" } : { value, more });
}

const PULSE = ["low", "high", "delay", "rise", "fall", "width", "period"];
const SINE = ["offset", "amplitude", "frequency"];

/** The values of `sin`, `pulse` and `pwl` with exactly the numbers that the editor writes. */
function waveform(kind: ComponentKind, text: string): Values | null {
  const [, name = "", inside = ""] = /^(\w+)\s*\(([^()]*)\)$/.exec(text) ?? [];
  const wave = { sin: "sine", pulse: "pulse", pwl: "pwl" }[name.toLowerCase()];
  if (wave === undefined) return null;
  if (wave === "pwl") return fits(kind, "points", inside) ? { wave, points: inside.trim() } : null;
  const keys = wave === "sine" ? SINE : PULSE;
  const numbers = wordsOf(inside);
  if (numbers.length !== keys.length) return null;
  if (!keys.every((key, index) => fits(kind, key, numbers[index] ?? ""))) return null;
  return { wave, ...Object.fromEntries(keys.map((key, index) => [key, numbers[index] ?? ""])) };
}

function source(kind: "voltage-source" | "current-source", element: ElementText, tail: string): Part {
  const custom = part(kind, element, { wave: "custom", custom: tail });
  const words = wordsOf(tail);
  const at = words.findIndex((word) => word.toLowerCase() === "ac");
  const ac = at < 0 ? "" : (words[at + 1] ?? "");
  if (at >= 0 && !fits(kind, "ac", ac)) return custom;
  const others = at < 0 ? words : [...words.slice(0, at), ...words.slice(at + 2)];
  const [first = "0", second] = others;
  const asValue = first.toLowerCase() === "dc" ? (second ?? "") : first;
  const isValue = others.length <= (first.toLowerCase() === "dc" ? 2 : 1);
  if (isValue && fits(kind, "value", asValue)) {
    return part(kind, element, { wave: "DC", value: asValue, ac });
  }
  // The text between, such as `sin (0 1 1k)`, may have a space.
  const values = waveform(kind, others.join(" "));
  return values ? part(kind, element, { ...values, ac }) : custom;
}

/** Kinds by the type of the model. */
const BY_MODEL: Record<string, [letter: string, kind: ComponentKind]> = {
  d: ["d", "diode"],
  npn: ["q", "npn"],
  pnp: ["q", "pnp"],
  njf: ["j", "njf"],
  pjf: ["j", "pjf"],
  nmos: ["m", "nmos"],
  pmos: ["m", "pmos"],
  sw: ["s", "switch"],
  vswitch: ["s", "switch"],
};

function modelledPart(
  letter: string,
  element: ElementText,
  tail: string,
  cards: OwnCards,
): Part | null {
  // The simulator has kinds of diodes that it does not name, such as those of straight lines.
  const type = element.kind ?? (letter === "d" ? letter : "");
  const [expected, usual] = BY_MODEL[type] ?? [];
  if (expected !== letter || !usual) return null;
  const [model, rest] = firstWord(tail);
  const card = cards.get(model);
  if (letter === "m") return mosfet(usual, element, model, rest, card);
  const own = card && definitionOf(card.kind).prefix.toLowerCase() === letter ? card : null;
  const kind = own?.kind ?? usual;
  if (element.nodes.length !== definitionOf(kind).pins.length) return null;
  return part(kind, element, own ? { ...own.values, more: rest } : { model, more: rest });
}

function mosfet(
  usual: ComponentKind,
  element: ElementText,
  model: string,
  rest: string,
  card: OwnCard | undefined,
): Part | null {
  const [, , source, body] = element.nodes;
  if (element.nodes.length !== 4) return null;
  const kind = source?.name === body?.name ? usual : (`${usual}-body` as ComponentKind);
  const own = card && (card.kind === kind || card.kind === usual) ? card.values : { model };
  let more = rest.replace(/\s*=\s*/g, "=");
  const size: Values = { w: "", l: "" };
  for (const key of ["w", "l"]) {
    const word = wordsOf(more).find((one) => one.toLowerCase().startsWith(`${key}=`));
    const value = word?.slice(2) ?? "";
    if (word === undefined || !fits(kind, key, value)) continue;
    size[key] = value;
    more = wordsOf(more)
      .filter((one) => one !== word)
      .join(" ");
  }
  return part(kind, element, { ...own, ...size, more });
}

/** Any element, with its statement as it is. */
export function asBlock(element: ElementText): Part {
  const { name, nodes, pieces } = element;
  const pins = uniquePins(element);
  const sides = blockSides(name.charAt(0).toLowerCase(), pins);
  const order = sides.flat();
  const [head = "", ...others] = pieces;
  // `$$` stands for a dollar sign, also in the text that `replaceAll` puts in.
  const escaped = (piece: string) => piece.replaceAll("$", "$$$$");
  const place = (index: number) => order.indexOf(pins[index]?.name ?? "") + 1;
  const placed = others.map((piece, index) => `$${place(index)}${escaped(piece)}`);
  return {
    kind: "block",
    name,
    values: {
      statement: (escaped(head.slice(name.length)) + placed.join("")).trim(),
      pins: sides.map((side) => side.join(" ")).join(" | "),
    },
    nodes: Object.fromEntries(pins.map((pin, index) => [pin.name, nodes[index]?.name ?? ""])),
  };
}

/** Names for the pins, each only once: `in1` and `in2` for a list of two. */
function uniquePins({ name, nodes }: ElementText): NamedPin[] {
  const names = usualNames(name.charAt(0).toLowerCase(), nodes);
  const count = (wanted: string) => names.filter((one) => one === wanted).length;
  const seen = new Map<string, number>();
  const used = new Set<string>();
  return names.map((wanted) => {
    const number = (seen.get(wanted) ?? 0) + 1;
    seen.set(wanted, number);
    let unique = count(wanted) > 1 ? `${wanted}${number}` : wanted;
    while (used.has(unique)) unique += "'";
    used.add(unique);
    return { name: unique, port: wanted };
  });
}

const NAMES: Record<string, string[]> = {
  e: ["out+", "out-", "in+", "in-"],
  g: ["out+", "out-", "in+", "in-"],
  t: ["1+", "1-", "2+", "2-"],
  o: ["1+", "1-", "2+", "2-"],
  u: ["1", "2", "ref"],
  q: ["c", "b", "e", "s"],
  m: ["d", "g", "s", "tj", "tc"],
  s: ["+", "-", "on", "ref"],
};

function usualNames(letter: string, nodes: NodeText[]): string[] {
  const names = nodes.length === 2 ? ["+", "-"] : (NAMES[letter] ?? []);
  return nodes.map(({ port }, index) => {
    // Spaces and bars would end the name in the list of pins.
    const own = (port ?? names[index] ?? "").replace(/[\s|]/g, "_");
    if (own !== "") return own;
    // The further controls of a polynomial.
    return letter === "e" || letter === "g" ? `in${index >> 1}${index % 2 ? "-" : "+"}` : `${index + 1}`;
  });
}
