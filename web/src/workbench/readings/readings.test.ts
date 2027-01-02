import { expect, test } from "vitest";
import type { WaveformSet } from "../../contracts";
import { type FixtureName, loadFixture } from "../../fixtures";
import { Readings } from "../readings";
import { setName, tableCsv, waveformCsv } from "./csv";
import { readings } from "./tables";

const titles = async (name: FixtureName) => readings(await loadFixture(name)).map(({ title }) => title);

test("each kind of result has its table", async () => {
  expect(await titles("rc-step")).toEqual(["Measurements"]);
  expect(await titles("distortion")).toContain("Harmonics of v(c)");
  expect(await titles("amplifier")).toContain("Operating point");
});

test("a sweep has a column for each point", async () => {
  const [table] = readings(await loadFixture("step-sweep"));
  expect(table?.head).toHaveLength(4);
  expect(table?.rows.every((row) => row.length === 4)).toBe(true);
});

test("a waveform file is like the one of the command line", () => {
  const wave = { quantity: "voltage", unit: "V", requested: true } as const;
  const set: WaveformSet = {
    ...{ id: 0, point: 0, analysis: 0, name: "ac", outer: [], length: 2, complete: true },
    scale: { ...wave, name: "frequency", real: Float64Array.of(10, 1e-12), imaginary: null },
    waves: [
      { ...wave, name: "v(a,b)", real: Float64Array.of(0.5, 0.1), imaginary: Float64Array.of(-0.25, NaN) },
    ],
  };
  const expected = 'frequency,"re(v(a,b))","im(v(a,b))"\n10,0.5,-0.25\n1e-12,0.1,NaN\n';
  expect(waveformCsv(set).join("")).toBe(expected);
});

test("a long waveform keeps every row", async () => {
  const result = await loadFixture("rc-step");
  const [set] = result.sets;
  if (!set) throw new Error("no table");
  const real = Float64Array.from({ length: 12_001 }, (_, index) => index);
  const waves = set.waves.slice(0, 1).map((wave) => ({ ...wave, real }));
  const lines = waveformCsv({ ...set, scale: null, waves, length: real.length }).join("").split("\n");
  expect(lines.slice(1, -1).map(Number)).toEqual([...real]);
  expect(setName(result, set)).toBe("tran");
});

test("quotes are doubled", () => {
  expect(tableCsv({ title: "", head: ['a"b'], rows: [["1,2"]] })).toBe('"a""b"\n"1,2"\n');
});

test("messages lead to their place", async () => {
  const places: unknown[] = [];
  const panel = new Readings((place) => [{ text: "There", follow: () => places.push(place) }]);
  const place = { file: "a.lib", from: 1, to: 2, line: 3, column: 1 };
  const diagnostic = { severity: "error", code: "E1", message: "no", hint: null, place } as const;
  panel.show({ ...(await loadFixture("failed")), diagnostics: [diagnostic] });
  const button = [...panel.element.querySelectorAll("button")].find((b) => b.textContent === "There");
  button?.click();
  expect(places).toEqual([place]);
});

test("what a model wrote stands among the notes", async () => {
  const panel = new Readings(() => []);
  const result = await loadFixture("rc-step");
  const points = result.points.map((point) => ({
    ...point,
    analyses: point.analyses.map((analysis) => ({ ...analysis, texts: ["too warm"] })),
  }));
  panel.show({ ...result, points });
  expect(panel.element.querySelector(".readings-messages")?.textContent).toBe("too warm");
});

test("the source of a compiled model is named", async () => {
  const panel = new Readings(() => []);
  const note = "the Verilog-A source `part.va` gives the model `part`";
  const shown = () => panel.element.querySelector(".readings-messages")?.textContent;
  panel.show({ ...(await loadFixture("rc-step")), notes: [note] });
  expect(shown()).toContain("part.va");
  panel.showMessages([]);
  expect(shown()).toBe("");
  panel.showMessages([], [note]);
  expect(shown()).toContain("part.va");
});
