/** Gives the netlists, steps and questions of a page what they do. Without it, the page is complete to read. */

import { persistently } from "../retry";
import { Circuit, Source } from "./circuit";
import { runWhenSeen, whenIdle } from "./nearby";
import { Queue } from "./runs";

export function mountLesson(page: Document): void {
  const queue = new Queue();
  const sources = [...page.querySelectorAll<HTMLElement>("[data-file]")].map((figure) => new Source(figure));
  const circuits = new Map<string, Circuit>();
  const mounted = page.querySelector("[data-note]") ? mountNotesOf(page, circuits, queue) : undefined;
  for (const figure of page.querySelectorAll<HTMLElement>("[data-circuit]")) {
    const names = figure.dataset["circuit"]?.split(" ") ?? [];
    const own = sources.filter(({ name }) => names.includes(name));
    const circuit = new Circuit(figure, own, queue, mounted);
    for (const source of own) source.readers.push(circuit);
    circuits.set(figure.id.replace("circuit-", ""), circuit);
  }
  runWhenSeen([...circuits.values()].filter(({ figure }) => "auto" in figure.dataset));
}

async function mountNotesOf(page: Document, circuits: ReadonlyMap<string, Circuit>, queue: Queue): Promise<void> {
  await new Promise<void>((resolve) => whenIdle(resolve));
  // If they do not load, the page is as it is without scripts.
  const notes = await persistently(() => import("./notes")).catch(() => null);
  notes?.mountNotes(page, circuits, queue);
}
