/** Gives the netlists, steps and questions of a page what they do. Without it, the page is complete to read. */

import { Question } from "./asks";
import { Circuit, Source } from "./circuit";
import { readSlide } from "./lesson/slide";
import { runWhenSeen } from "./nearby";
import { Queue } from "./runs";
import { Step } from "./steps";

export function mountLesson(page: Document): void {
  const queue = new Queue();
  const sources = [...page.querySelectorAll<HTMLElement>("[data-file]")].map((figure) => new Source(figure));
  const circuits = new Map<string, Circuit>();
  for (const figure of page.querySelectorAll<HTMLElement>("[data-circuit]")) {
    const names = figure.dataset["circuit"]?.split(" ") ?? [];
    const own = sources.filter(({ name }) => names.includes(name));
    const circuit = new Circuit(figure, own, queue);
    for (const source of own) source.readers.push(circuit);
    circuits.set(figure.id.replace("circuit-", ""), circuit);
  }
  mountNotes(page, circuits, queue);
  runWhenSeen([...circuits.values()].filter(({ figure }) => "auto" in figure.dataset));
}

/** The elements that `scripts/docs/notes.ts` left for comments of the text. */
function mountNotes(page: Document, circuits: ReadonlyMap<string, Circuit>, queue: Queue): void {
  const done = new Map<Element, Set<string>>();
  for (const note of page.querySelectorAll<HTMLElement>("[data-note]")) {
    const { note: kind, on = "", text = "" } = note.dataset;
    const circuit = circuits.get(on);
    if (!circuit) continue;
    if (kind === "slide") circuit.addSlide(readSlide(text));
    if (kind === "ask") note.replaceWith(new Question(text, circuit, queue).element);
    if (kind !== "try") continue;
    // Below the sentence. Two numbers of it may come from the same change.
    const place = note.closest("li, p, blockquote") ?? note;
    const known = done.get(place) ?? new Set();
    done.set(place, known);
    if (known.has(`${on} ${text}`)) continue;
    known.add(`${on} ${text}`);
    addStep(place, new Step(text, circuit).element);
  }
}

/** After the steps that are there already, in the order of the text. */
function addStep(place: Element, step: HTMLElement): void {
  if (place.matches("li")) return place.append(step);
  let last = place;
  while (last.nextElementSibling?.matches(".step")) last = last.nextElementSibling;
  last.after(step);
}
