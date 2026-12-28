/** The netlists of drawings, in the real simulator. */

import { beforeAll, describe, expect, test } from "vitest";
import type { SimulationResult, WaveformSet } from "../../src/contracts";
import { SCHEMATIC_EXAMPLES } from "../../src/schematic/examples";
import { DOWN, ground, label, part } from "../../src/schematic/examples/draw";
import { CATALOGUE } from "../../src/schematic/model/catalogue";
import { generateNetlist } from "../../src/schematic/model/netlist";
import { parseNumber } from "../../src/schematic/model/values";
import { drawing } from "../../src/schematic/model/testing";
import { loadWasm, request, simulate } from "./load";

let wasm: Awaited<ReturnType<typeof loadWasm>>;

beforeAll(async () => {
  wasm = await loadWasm();
});

function run(document: Parameters<typeof generateNetlist>[0]): SimulationResult {
  const { text, files, problems } = generateNetlist(document);
  expect(problems).toEqual([]);
  expect(wasm.check(request(text, { files })).diagnostics).toEqual([]);
  const result = simulate(text, { files });
  const errors = result.points.flatMap(({ error, analyses }) => [
    error,
    ...analyses.flatMap((one) => [one.error, ...one.measurements.map((each) => each.error)]),
  ]);
  expect(errors.filter((error) => error !== null)).toEqual([]);
  expect(result.status).toBe("done");
  return result;
}

const results = new Map<string, SimulationResult>();

function example(id: string): SimulationResult {
  const known = results.get(id);
  if (known) return known;
  const found = SCHEMATIC_EXAMPLES.find((one) => one.id === id);
  if (!found) throw new Error(`no example ${id}`);
  const result = run(found.document);
  results.set(id, result);
  return result;
}

const setOf = (result: SimulationResult, name: string): WaveformSet => {
  const set = result.sets.find((one) => one.name === name);
  if (!set) throw new Error(`no ${name}`);
  return set;
};
const wave = (set: WaveformSet, name: string): Float64Array => {
  const found = set.waves.find((one) => one.name === name);
  if (!found) throw new Error(`no ${name}`);
  return found.real;
};
const measured = (result: SimulationResult, name: string): number =>
  result.points
    .flatMap(({ analyses }) => analyses.flatMap(({ measurements }) => measurements))
    .find((one) => one.name === name)?.value ?? NaN;
const least = (values: Float64Array) => values.reduce((a, b) => Math.min(a, b));
const most = (values: Float64Array) => values.reduce((a, b) => Math.max(a, b));
const distortion = (result: SimulationResult) =>
  result.points[0]?.analyses.flatMap(({ fourier }) => fourier)[0]?.distortion ?? NaN;

describe("examples", () => {
  test("use every kind of component", () => {
    const parts = SCHEMATIC_EXAMPLES.flatMap(({ document }) => document.components);
    const used = new Set(parts.map(({ kind }) => kind));
    expect(CATALOGUE.map(({ kind }) => kind).filter((kind) => !used.has(kind))).toEqual([]);
  });

  test.each(SCHEMATIC_EXAMPLES)("$id has no problems and shows something", ({ id, document }) => {
    const { text, files } = generateNetlist(document);
    const { requested } = wasm.check(request(text, { files }));
    expect(requested.length).toBeGreaterThan(0);
    const { sets } = example(id);
    expect(sets.some((set) => set.scale && set.waves.some((one) => one.requested))).toBe(true);
  });

  test("the RC filter needs one time constant for 63 %", () => {
    expect(measured(example("rc-low-pass"), "t63")).toBeCloseTo(470e-6, 5);
  });

  test("the resonance has three curves", () => {
    expect(example("rlc-resonance").points).toHaveLength(3);
  });

  test("the supplies have the voltages that they promise", () => {
    expect(most(wave(setOf(example("bridge-rectifier"), "tran"), "v(out)"))).toBeGreaterThan(14.5);
    expect(measured(example("bridge-rectifier"), "ripple")).toBeLessThan(1.5);
    const zener = example("zener-regulator");
    expect(measured(zener, "after")).toBeLessThan(measured(zener, "before") / 50);
    expect(measured(example("buck-converter"), "vavg")).toBeCloseTo(5, 0);
  });

  test("the amplifier has a gain of about a hundred", () => {
    const out = wave(setOf(example("common-emitter"), "tran"), "v(out)");
    const gain = (most(out) - least(out)) / 20e-3;
    expect(gain).toBeGreaterThan(90);
    expect(gain).toBeLessThan(150);
  });

  test("the LEDs flash in turn", () => {
    const set = setOf(example("led-flasher"), "tran");
    const [a, b] = [wave(set, "i(v_r1)"), wave(set, "i(v_r4)")];
    const isOn = (values: Float64Array, row: number) => (values[row] ?? 0) > 5e-3;
    let changes = 0;
    for (let row = 1; row < a.length; row++) {
      if (isOn(a, row) !== isOn(a, row - 1)) changes++;
    }
    // A slow blink, and no ringing between two flashes.
    expect(changes).toBeGreaterThan(12);
    expect(changes).toBeLessThan(20);
    // By time and not by row: steps are short where the LEDs change.
    const time = set.scale?.real ?? new Float64Array();
    let together = 0;
    for (let row = 1; row < a.length; row++) {
      if (isOn(a, row) && isOn(b, row)) together += (time[row] ?? 0) - (time[row - 1] ?? 0);
    }
    expect(together / (time.at(-1) ?? 0)).toBeLessThan(0.1);
  });

  test("the bipolar output distorts and the JFET one does not", () => {
    expect(distortion(example("push-pull"))).toBeGreaterThan(5);
    expect(distortion(example("jfet-buffer"))).toBeLessThan(0.1);
  });

  test("the mirror copies 1 mA", () => {
    const [current = NaN] = wave(setOf(example("current-mirror"), "op"), "i(v_q2_c)");
    expect(Math.abs(current / 1e-3 - 1)).toBeLessThan(0.1);
  });

  test("the inverter goes from one supply to the other", () => {
    const out = wave(setOf(example("cmos-inverter"), "dc"), "v(out)");
    expect(out[0]).toBeCloseTo(5, 3);
    expect(out.at(-1)).toBeCloseTo(0, 3);
  });

  test("the capacitor holds what it sampled", () => {
    const set = setOf(example("sample-and-hold"), "tran");
    const [input, out] = [wave(set, "v(in)"), wave(set, "v(out)")];
    const at = (time: number) => (set.scale?.real ?? new Float64Array()).findIndex((one) => one >= time);
    expect(out[at(240e-6)]).toBeCloseTo(input[at(240e-6)] ?? NaN, 1);
    expect(out[at(390e-6)]).toBeCloseTo(out[at(260e-6)] ?? NaN, 1);
    expect(Math.abs((input[at(390e-6)] ?? 0) - (out[at(390e-6)] ?? 0))).toBeGreaterThan(0.5);
  });

  test("the digital circuits do what they say", () => {
    // Four bits reach 15 steps of 16, and the capacitor is slower than the last one is short.
    expect(measured(example("r-2r-converter"), "highest")).toBeCloseTo((5 * 15) / 16, 2);
    const ring = measured(example("ring-oscillator"), "period");
    expect(ring).toBeGreaterThan(80e-9);
    expect(ring).toBeLessThan(200e-9);
    const counter = setOf(example("led-counter"), "tran");
    const at = (time: number) => (counter.scale?.real ?? new Float64Array()).findIndex((one) => one >= time);
    const number = (time: number) =>
      [3, 2, 1, 0].reduce((sum, bit) => 2 * sum + Number((wave(counter, `v(q${bit})`)[at(time)] ?? 0) > 2.5), 0);
    // The clock rises for the first time after 0.25 s.
    expect([0.2, 0.3, 1.3, 5.3, 7.7].map(number)).toEqual([0, 1, 3, 11, 15]);
    const gates = setOf(example("gates"), "tran");
    const when = (name: string) => {
      const row = (time: number) => (gates.scale?.real ?? new Float64Array()).findIndex((one) => one >= time);
      const levels = wave(gates, `v(${name})`);
      return [0.25, 0.75, 1.25, 1.75].map((time) => Number((levels[row(time * 1e-3)] ?? 0) > 0.5)).join("");
    };
    expect(["a", "b", "and", "or", "xor", "nor"].map(when)).toEqual(["0101", "0110", "0100", "0111", "0011", "1000"]);
  });

  test("the op-amp circuits do what they say", () => {
    const volume = wave(setOf(example("volume-control"), "tran"), "v(out)");
    expect(most(volume)).toBeCloseTo(8.25, 1);
    expect(measured(example("sallen-key"), "corner")).toBeCloseTo(1022, -2);
    const { scale, waves } = setOf(example("wien-bridge"), "tran");
    const out = waves.find((one) => one.name === "v(out)")?.real ?? new Float64Array();
    expect(most(out)).toBeGreaterThan(5);
    expect(most(out)).toBeLessThan(14);
    const rises = [...(scale?.real ?? [])].filter(
      (time, row) => time > 20e-3 && (out[row - 1] ?? 0) < 0 && (out[row] ?? 0) >= 0,
    );
    expect(rises.length / 20e-3).toBeCloseTo(1000, -2);
  });
});

describe("the op-amp", () => {
  const follower = (
    values: Record<string, string>,
    input: Record<string, string>,
    asks: string[],
  ) =>
    run(
      drawing(
        [
          part("voltage-source", "V1", -4, 2, input),
          part("opamp", "X1", 0, 0, values),
          ground(-4, 6),
          label("out", 6, 1),
        ],
        [
          [-4, 2, 0, 2],
          [0, 0, 0, -3, 6, -3, 6, 1],
          [5, 1, 6, 1],
        ],
        asks,
      ),
    );

  test("has the bandwidth and the gain that are asked for", () => {
    const result = follower({ gain: "1k", gbw: "2meg" }, { value: "1", ac: "1" }, [
      ".op",
      ".ac dec 50 10 100meg",
      ".meas ac corner when vdb(out)=-3.0103 fall=1",
    ]);
    expect(measured(result, "corner") / 2e6).toBeCloseTo(1, 1);
    expect(wave(setOf(result, "op"), "v(out)")[0]).toBeCloseTo(1000 / 1001, 4);
  });

  test.each([
    ["200k", "1meg"],
    ["1meg", "10k"],
    ["1.2meg", "20k"],
    ["10meg", "1k"],
    ["1", "100meg"],
  ])("has a gain of %s with a bandwidth of %s", (gain, gbw) => {
    const parts = [
      part("voltage-source", "V1", -4, 2, { value: "0", ac: "1" }),
      part("opamp", "X1", 0, 0, { gain, gbw }),
      ...[ground(-4, 6), ground(0, 0), label("out", 5, 1)],
      part("resistor", "R1", 5, 1, { value: "1g" }, DOWN),
      ground(5, 5),
    ];
    const result = run(drawing(parts, [[-4, 2, 0, 2]], [".ac lin 1 1u 1u"]));
    const [real = NaN] = wave(setOf(result, "ac"), "v(out)");
    expect(real / (parseNumber(gain) ?? NaN)).toBeCloseTo(1, 3);
  });

  test("moves its output no faster than the slew rate", () => {
    const step = { wave: "pulse", high: "10", width: "1m", period: "2m" };
    const result = follower({ slew: "2meg" }, step, [
      ".tran 20n 20u",
      ".meas tran t trig v(out) val=2 rise=1 targ v(out) val=8 rise=1",
    ]);
    expect(measured(result, "t") / 3e-6).toBeCloseTo(1, 1);
  });

  test("stays within its limits", () => {
    const sweep = follower({ vp: "8", vn: "-3" }, { value: "0" }, [".dc V1 -20 20 0.5"]);
    const out = wave(setOf(sweep, "dc"), "v(out)");
    expect(most(out)).toBeCloseTo(8, 0);
    expect(least(out)).toBeCloseTo(-3, 0);
    expect(wave(setOf(sweep, "dc"), "v(out)")[42]).toBeCloseTo(1, 2);
  });
});

describe("diodes", () => {
  /** The voltage across a diode that carries a current. */
  const drop = (kind: "led" | "zener", values: Record<string, string>, amperes: string) => {
    // Current flows forward through an LED, and backward through a Zener diode.
    const turn = kind === "led" ? DOWN : { rotation: 270 as const };
    const diode = part(kind, "D1", 0, kind === "led" ? 0 : 4, values, turn);
    const source = part("current-source", "I1", -5, 4, { value: amperes }, { rotation: 270 });
    const parts = [source, diode, ground(0, 4), label("x", 0, 0)];
    const lines = [
      [-5, 0, 0, 0],
      [-5, 4, 0, 4],
    ];
    return wave(setOf(run(drawing(parts, lines, [".op"])), "op"), "v(x)")[0];
  };

  test("an LED has its forward voltage", () => {
    expect(drop("led", { vf: "3.1", if: "10m" }, "10m")).toBeCloseTo(3.1, 2);
  });

  test("a Zener diode has its breakdown voltage", () => {
    expect(drop("zener", { bv: "6.2", ibv: "5m" }, "5m")).toBeCloseTo(6.2, 1);
  });
});
