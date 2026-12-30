import { expect, test } from "vitest";
import { loadFixture } from "../fixtures";
import { resultOf, seconds, wave } from "../scope/testing";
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

test("envelopes over time are drawn with their size in volts", () => {
  const envelope = wave("v(out)", [3, 0], { imaginary: Float64Array.of(4, -1) });
  const result = resultOf("env", seconds([0, 1]), [envelope]);
  const all = views({ ...result, sets: [...result.sets, { ...result.sets[0]!, name: "envharm" }] });
  expect(all.map(({ title }) => title)).toEqual(["env magnitude"]);
});
