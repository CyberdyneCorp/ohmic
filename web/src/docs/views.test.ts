import { expect, test } from "vitest";
import { loadFixture } from "../fixtures";
import { type View, views } from "./views";

const keptIn = (all: View[]) => all.map((view) => view.kind === "traces" && view.picture.traces.some(({ kept }) => kept));

test("the curves of an earlier result stay behind those of the same analysis", async () => {
  const result = await loadFixture("rc-step");
  expect(keptIn(views(result, result))).toContain(true);
});

test("an earlier result without this analysis has nothing to stay", async () => {
  const [step, amplifier] = [await loadFixture("rc-step"), await loadFixture("amplifier")];
  for (const before of [amplifier, { ...amplifier, sets: [] }]) {
    const all = views(step, before);
    expect(all.length).toBeGreaterThan(0);
    expect(keptIn(all)).not.toContain(true);
  }
});
