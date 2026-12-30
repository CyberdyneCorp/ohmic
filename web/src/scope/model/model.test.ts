import { expect, test } from "vitest";
import { loadFixture } from "../../fixtures";
import { resultOf, sceneFrom, seconds, wave } from "../testing";
import { limited, moved, shareAt, valueAtShare, zoomed } from "./axis";
import { added, type Channel, firstChannels, gainFor, turned, withAutomaticGains } from "./channels";
import { tablesOf } from "./curves";
import { linearScale, logScale, phaseScale } from "./fit";

test("steps become curves of one table", async () => {
  const [transient, response] = tablesOf(await loadFixture("step-sweep"));
  expect(transient).toMatchObject({ key: "tran", title: "Transient", kind: "time" });
  expect(response!.kind).toBe("response");
  expect(transient!.curves.map(({ label }) => label)).toEqual(["r=500", "r=1e3", "r=2e3"]);
});

test("every round of an outer sweep is a curve", async () => {
  const [table] = tablesOf(await loadFixture("transistor-curves"));
  expect(table!.curves).toHaveLength(5);
  expect(table!.curves[1]!.label).toBe("vgs=1.50V");
  expect(table!.curves.map(({ x }) => [x[0], x.length, x.at(-1)])).toEqual(
    Array.from({ length: 5 }, () => [0, 51, 5]),
  );
});

test("a table without an axis has values, and noise has its own kind", async () => {
  const kinds = async (name: "noise" | "amplifier") =>
    tablesOf(await loadFixture(name)).map(({ kind }) => kind);
  expect(await kinds("noise")).toEqual(["noise", "values"]);
  expect(await kinds("amplifier")).toEqual(["values", "response"]);
});

test("unfinished results keep the curves that are complete", async () => {
  const result = await loadFixture("step-sweep");
  const later = { ...result, status: "running" as const };
  expect(tablesOf(result)[0]!.curves[0]).toBe(tablesOf(later)[0]!.curves[0]);
  // The curves of the other steps do not pile up on those of the first one.
  expect(tablesOf(result)[0]!.curves).toHaveLength(3);
});

test("requested signals come first, else voltages that change", async () => {
  const names = async (name: "step-sweep" | "distortion") =>
    sceneFrom(await loadFixture(name)).channels.map(({ source }) => "name" in source && source.name);
  expect(await names("step-sweep")).toEqual(["v(in)", "v(out)"]);
  expect(await names("distortion")).toEqual(["v(b)", "v(c)"]);
});

test("a maths channel calculates its values once", async () => {
  const scene = sceneFrom(await loadFixture("rc-step"));
  const source = { kind: "maths", operation: "difference", a: "v(in)", b: "v(out)" } as const;
  const values = scene.curve.values(source)!;
  expect(values.unit).toBe("V");
  expect(values.real[0]).toBe(0);
  expect(scene.curve.values(source)).toBe(values);
  expect(scene.curve.values({ ...source, b: "v(gone)" })).toBeNull();
});

test("channels take the first free colour, and the last one makes room", () => {
  const signal = (name: string) => ({ kind: "signal", name }) as const;
  let channels: Channel[] = [];
  for (const name of ["a", "b", "c", "d", "e", "f"]) channels = added(channels, signal(name));
  expect(channels.map(({ id }) => id)).toEqual([1, 2, 3, 4, 5, 6]);
  channels = added(channels, signal("g"));
  expect(channels[5]).toMatchObject({ id: 6, source: { name: "g" } });
  expect(added([channels[0]!, channels[2]!], signal("h"))[1]).toMatchObject({ id: 2 });
});

test("a scale shows everything with round steps", () => {
  for (const [low, high] of [[0, 1], [-10, 10], [3.299, 3.301], [-1e-6, 5e-6], [5, 5], [0, 0], [-1, -0.2]]) {
    const { perDivision, position } = gainFor([low!, high!]);
    for (const value of [low!, high!]) {
      expect(Math.abs(value / perDivision + position)).toBeLessThanOrEqual(4);
    }
  }
  expect(gainFor([0, 1])).toMatchObject({ perDivision: 0.2, position: -2.5 });
});

test("channels with the same unit share a scale unless one would be tiny", () => {
  const time = seconds([0, 1, 2]);
  const [large, small, tiny] = [wave("a", [0, 5, 0]), wave("b", [0, 1, 0]), wave("c", [0, 0.01, 0])];
  const { channels } = sceneFrom(resultOf("tran", time, [large, small, tiny]));
  const [a, b, c] = channels.map(({ gain }) => gain.perDivision);
  expect(b).toBe(a);
  expect(c).toBeLessThan(a! / 100);
});

test("turning the scale keeps zero in its place, or else the middle", () => {
  expect(turned({ automatic: true, perDivision: 1, position: 2 }, 1)).toEqual({
    automatic: false,
    perDivision: 2,
    position: 2,
  });
  // 100 V in the middle of the screen stay there.
  expect(turned({ automatic: true, perDivision: 1, position: -100 }, -1).position).toBe(-200);
});

test("the axis moves and zooms around a place", () => {
  const axis = { low: 10, high: 1000, log: true };
  expect(valueAtShare(axis, 0.5)).toBeCloseTo(100, 9);
  expect(shareAt(axis, 100)).toBeCloseTo(0.5, 9);
  const [low, high] = zoomed(axis, 0.5, 0.5);
  expect([low, high].map(Math.round)).toEqual([32, 316]);
  expect(moved(axis, 0.5).map(Math.round)).toEqual([100, 10000]);
  const full = [0, 10] as const;
  expect(limited([2, 4], full, false)).toEqual([2, 4]);
  const beside = limited([100, 110], full, false);
  expect(beside[0]).toBeLessThan(10);
  expect(limited([5, 5], full, false)[1] - limited([5, 5], full, false)[0]).toBeGreaterThan(0);
  expect(limited([NaN, 1], full, false)).toEqual(full);
});

test("vertical scales have round ends", () => {
  expect(linearScale([0.1, 0.93])).toMatchObject({ low: 0, high: 1 });
  expect(linearScale([5, 5]).high).toBeCloseTo(5.6, 9);
  expect(phaseScale([-170, -3])).toMatchObject({ low: -180, high: 0 });
  expect(phaseScale([-170, -3]).ticks).toHaveLength(5);
  const log = logScale([3e-12, 4e-9]);
  expect([log.low, log.high].map((v) => Math.log10(v).toFixed(6))).toEqual(["-12.000000", "-8.000000"]);
});

test("digital signals lie below each other", () => {
  const level = { quantity: "logic", unit: "" } as const;
  for (const count of [1, 2, 3, 4, 6]) {
    const waves = Array.from({ length: count }, (_, index) => wave(`v(d${index})`, [0, 1], { ...level, requested: true }));
    const table = tablesOf(resultOf("tran", seconds([0, 1]), waves))[0]!;
    const lanes = withAutomaticGains(firstChannels(table), table).map(({ gain }) => gain);
    expect(lanes).toHaveLength(count);
    let ceiling = 4;
    for (const { perDivision, position } of lanes) {
      expect(position + 1 / perDivision).toBeLessThan(ceiling);
      ceiling = position;
    }
    expect(ceiling).toBeGreaterThan(-4);
  }
});

test("digital signals lie above the voltages and not over them", () => {
  const level = { quantity: "logic", unit: "", requested: true } as const;
  const analog = [[0, 5], [-3, 4], [5, 5], [-5, -5], [0, 0], [3.299, 3.301], [-1e-6, 5e-6]];
  for (const count of [1, 2, 3, 4, 5]) {
    for (const values of analog) {
      const digital = Array.from({ length: count }, (_, index) => wave(`v(d${index})`, [0, 1], level));
      const waves = [wave("v(a)", values, { requested: true }), ...digital];
      const table = tablesOf(resultOf("tran", seconds([0, 1]), waves))[0]!;
      const [voltage, ...lanes] = withAutomaticGains(firstChannels(table), table).map(({ gain }) => gain);
      const places = values.map((value) => value / voltage!.perDivision + voltage!.position);
      let ceiling = 4;
      for (const { perDivision, position } of lanes) {
        expect(position + 1 / perDivision).toBeLessThan(ceiling);
        ceiling = position;
      }
      expect(Math.max(...places)).toBeLessThan(ceiling);
      expect(Math.min(...places)).toBeGreaterThan(-4);
      if (values[0] !== values[1]) expect(Math.abs(places[1]! - places[0]!)).toBeGreaterThan(1);
    }
  }
});

test("voltages and digital levels both come up", () => {
  const level = { quantity: "logic", unit: "" } as const;
  const waves = [wave("v(q)", [0, 1], level), wave("v(out)", [0, 5]), wave("v(x)", [1, 1], level)];
  const table = tablesOf(resultOf("tran", seconds([0, 1]), waves))[0]!;
  const names = firstChannels(table).map(({ source }) => source.kind === "signal" && source.name);
  expect(names).toEqual(["v(out)", "v(q)"]);
});

test("envelopes over time show their size and both parts", () => {
  const envelope = wave("v(out)", [3, 0], { imaginary: Float64Array.of(4, -1) });
  const result = resultOf("env", seconds([0, 1]), [envelope]);
  const table = tablesOf(result)[0]!;
  expect([table.title, table.kind]).toEqual(["Envelopes", "time"]);
  const real = (name: string) => [...table.curves[0]!.values({ kind: "signal", name })!.real];
  expect([real("vm(out)"), real("vr(out)"), real("vi(out)")]).toEqual([[5, 1], [3, 0], [4, -1]]);
  // Curves are kept by their set, so it must be the same again.
  expect(tablesOf(result)[0]!.curves[0]).toBe(table.curves[0]);

  const outer = [wave("sweep(frequency)", [1e9, 1e9], { quantity: "frequency", unit: "Hz" })];
  const harmonics = { ...result, sets: [{ ...result.sets[0]!, name: "envharm", outer }] };
  expect(tablesOf(harmonics)[0]!.signals.map(({ name }) => name)).toEqual(["vm(out)"]);
});
