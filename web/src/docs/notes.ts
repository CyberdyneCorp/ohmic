/** The steps, sliders and questions of a page. They load after the text and the buttons of its netlists. */

import { Question } from "./asks";
import type { Circuit } from "./circuit";
import { readSlide } from "./lesson/slide";
import type { Queue } from "./runs";
import { Step } from "./steps";

/** The elements that `scripts/docs/notes.ts` left for comments of the text. */
export function mountNotes(page: Document, circuits: ReadonlyMap<string, Circuit>, queue: Queue): void {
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
