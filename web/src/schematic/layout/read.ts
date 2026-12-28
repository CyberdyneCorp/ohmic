/** From a netlist that the simulator took apart to the parts of a drawing. */

import { lowerName } from "../model/case";
import type { ElementText, HiddenElement, NetlistOutline } from "../../contracts";
import { isGroundName } from "../model/connectivity";
import { type OwnCard, findOpamp, opampValues, readCard, withoutOpamp } from "./cards";
import { isWritten, modulesOf } from "./digital";
import { type Meter, mergePotentiometers, mergeTransformers, readSave } from "./merge";
import { GROUND, type Part, type Plan, type Probe } from "./plan";
import { recognise } from "./recognise";

/** With one name for ground, as the drawing knows only one. */
const withGround = (element: ElementText): ElementText => ({
  ...element,
  nodes: element.nodes.map((node) => (isGroundName(node.name) ? { ...node, name: GROUND } : node)),
});

export function planOf(outline: NetlistOutline, files: Record<string, string> = {}): Plan {
  const { title, hidden } = outline;
  const elements = outline.elements.map(withGround);
  const modules = modulesOf(outline.rest, files);
  const cards = new Map<string, OwnCard>();
  for (const line of outline.rest) {
    const card = readCard(line);
    if (card) cards.set(card.name, card);
  }
  const start = findOpamp(outline.rest);
  const parts = elements.map((element) => {
    const opamp = start >= 0 ? asOpamp(element) : null;
    return opamp ?? recognise(element, cards, modules);
  });
  const rest = outline.rest.filter((line) => !isWritten(line, parts));
  const whole = mergeTransformers(mergePotentiometers(parts), elements);
  // The editor writes these again, unless something else needs them as well.
  const isElsewhere = (name: string, lines: string[]) =>
    [...lines, ...whole.filter(({ kind }) => kind === "block").map(textOfBlock)].some((text) =>
      lowerName(text).split(/[\s()]+/).includes(name),
    );
  const withoutCards = rest.filter((line) => {
    const card = readCard(line);
    return !card || isElsewhere(card.name, rest.filter((other) => other !== line));
  });
  const opampAt = findOpamp(withoutCards);
  const lines = opampAt >= 0 ? withoutOpamp(withoutCards, opampAt) : withoutCards;
  const kept = opampAt >= 0 && isElsewhere("opamp", lines) ? withoutCards : lines;
  const { probes, meters, others } = probesOf(kept, whole);
  const comments = elements.flatMap(commentsOf);
  return {
    title,
    parts: withoutMeters(whole, meters),
    probes,
    directives: [...others, ...comments].join("\n").trim(),
    notes: notesOf(hidden, comments.length),
  };
}

const textOfBlock = ({ values }: Part): string => values["statement"] ?? "";

function asOpamp({ name, nodes, pieces }: ElementText): Part | null {
  const values = nodes.length === 3 ? opampValues((pieces.at(-1) ?? "").trim()) : null;
  if (!values || !/^x/i.test(name)) return null;
  const [plus = "", minus = "", out = ""] = nodes.map((node) => node.name);
  return { kind: "opamp", name, values, nodes: { plus, minus, out } };
}

/** Lines that ask only for what probes show become probes. */
function probesOf(
  lines: string[],
  parts: Part[],
): { probes: Probe[]; meters: Meter[]; others: string[] } {
  const probes: Probe[] = [];
  const meters: Meter[] = [];
  const others = lines.filter((line, index) => {
    const isWhole = /^\.save\s/i.test(line) && !lines[index + 1]?.startsWith("+");
    const found = isWhole ? readSave(line, parts) : null;
    if (!found) return true;
    probes.push(...found.probes);
    meters.push(...found.meters);
    return false;
  });
  return { probes, meters, others };
}

/** Takes the sources of 0 V away. Current probes stand for them. */
function withoutMeters(parts: Part[], meters: Meter[]): Part[] {
  for (const { source, part, pin } of meters) part.nodes[pin] = source.nodes["plus"] ?? "";
  const sources = new Set(meters.map(({ source }) => source));
  return parts.filter((part) => !sources.has(part));
}

/** A comment behind an element names it, now that it stands somewhere else. */
const commentsOf = ({ name, comments }: ElementText): string[] =>
  comments
    .map((comment) => comment.replace(/^([;*$#]|\/\/)+\s*/, "").trim())
    .filter((comment) => comment !== "")
    .map((comment) => `* ${name}: ${comment}`);

const MOST_NAMES = 8;

function listOf(names: string[]): string {
  const more = names.length - MOST_NAMES;
  return names.slice(0, MOST_NAMES).join(", ") + (more > 0 ? ` and ${more} more` : "");
}

function notesOf(hidden: HiddenElement[], comments: number): string[] {
  const notes: string[] = [];
  const inConditions = hidden.filter(({ file }) => file === null).map(({ name }) => name);
  if (inConditions.length > 0) {
    notes.push(
      `Not drawn, because an .if decides about them: ${listOf(inConditions)}. They stay in the statements below the sheet.`,
    );
  }
  for (const file of new Set(hidden.flatMap((one) => one.file ?? []))) {
    const names = hidden.filter((one) => one.file === file).map(({ name }) => name);
    notes.push(`Not drawn, because ${file} has them: ${listOf(names)}. They still take part.`);
  }
  if (comments > 0) notes.push("Comments beside elements went to the statements below the sheet.");
  return notes;
}
