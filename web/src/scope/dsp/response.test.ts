import { expect, test } from "vitest";
import { combine, unitOf } from "./maths";
import { type Complex, decibels, groupDelay, integratedNoise, margins, phase } from "./response";

/** `gain / ((1 + jf/p0) (1 + jf/p1) ...)` */
function poles(frequency: Float64Array, gain: number, ...corners: number[]): Complex {
  const response = { real: frequency.map(() => gain), imaginary: frequency.map(() => 0) };
  frequency.forEach((f, i) => {
    for (const corner of corners) {
      const [re, im, x] = [response.real[i]!, response.imaginary[i]!, f / corner];
      response.real[i] = (re + im * x) / (1 + x * x);
      response.imaginary[i] = (im - re * x) / (1 + x * x);
    }
  });
  return response;
}

const decades = (from: number, to: number, each: number) =>
  Float64Array.from({ length: (to - from) * each + 1 }, (_, i) => 10 ** (from + i / each));

test("three equal poles: a gain of 8 is the limit", () => {
  // At sqrt(3) of the corner the phase is -180 degrees and the gain 1/8.
  const f = decades(0, 5, 200);
  const found = margins(f, poles(f, 4, 1000, 1000, 1000));
  expect(found.phaseCrossover! / 1000).toBeCloseTo(Math.sqrt(3), 3);
  expect(found.gainMargin).toBeCloseTo(20 * Math.log10(2), 3);
  const unity = Math.sqrt(4 ** (2 / 3) - 1);
  expect(found.unityFrequency! / 1000).toBeCloseTo(unity, 3);
  expect(found.phaseMargin).toBeCloseTo(180 - (3 * Math.atan(unity) * 180) / Math.PI, 2);
});

test("an unstable loop has negative margins, and one pole has no gain margin", () => {
  const f = decades(0, 7, 100);
  const unstable = margins(f, poles(f, 80, 1000, 1000, 1000));
  expect(unstable.phaseMargin).toBeLessThan(0);
  expect(unstable.gainMargin).toBeCloseTo(-20, 2);
  const single = margins(f, poles(f, 100, 1000));
  expect(single.phaseMargin).toBeCloseTo(90.573, 2);
  expect(single.gainMargin).toBeNull();
  expect(margins(f, poles(f, 0.5, 1000)).unityFrequency).toBeNull();
});

test("a phase goes on beyond half a turn", () => {
  const f = decades(0, 6, 50);
  const angle = phase(poles(f, 1, 1000, 1000, 1000, 1000));
  expect(angle.at(-1)).toBeCloseTo(-360, 0);
  expect(decibels(poles(f, 10, 1000))[0]).toBeCloseTo(20, 4);
});

test("the delay of a pole", () => {
  const f = decades(1, 5, 200);
  const delay = groupDelay(f, phase(poles(f, 1, 1000)));
  f.forEach((at, i) => {
    if (i === 0 || i === f.length - 1) return;
    const exact = 1 / (2 * Math.PI * 1000 * (1 + (at / 1000) ** 2));
    expect(delay[i]! / exact).toBeCloseTo(1, 3);
  });
});

test("the noise of an RC filter is kT/C", () => {
  const f = decades(0, 10, 50);
  const density = f.map((at) => 4e-9 / Math.hypot(1, at / 1e6));
  expect(integratedNoise(f, density) / (4e-9 * Math.sqrt((Math.PI / 2) * 1e6))).toBeCloseTo(1, 3);
  const pink = f.map((at) => 1 / Math.sqrt(at));
  expect(integratedNoise(f, pink)).toBeCloseTo(Math.sqrt(10 * Math.LN10), 9);
});

test("maths on real and complex waveforms", () => {
  const x = Float64Array.of(0, 1, 3, 4);
  const real = (...values: number[]) => ({ real: Float64Array.from(values), imaginary: null, unit: "V" });
  const [a, b] = [real(1, 2, 6, 8), real(1, 4, 2, 4)];
  expect([...combine("sum", x, a, b).real]).toEqual([2, 6, 8, 12]);
  expect([...combine("difference", x, a, b).real]).toEqual([0, -2, 4, 4]);
  expect([...combine("product", x, a, b).real]).toEqual([1, 8, 12, 32]);
  expect([...combine("ratio", x, a, b).real]).toEqual([1, 0.5, 3, 2]);
  expect([...combine("integral", x, a, b).real]).toEqual([0, 1.5, 9.5, 16.5]);
  // Exact for a parabola inside, although the steps differ.
  const square = combine("derivative", x, { ...a, real: x.map((t) => t * t) }, b).real;
  expect([...square.slice(1, 3)]).toEqual([2, 6]);
  const complex = (re: number, im: number) => ({
    real: Float64Array.of(re),
    imaginary: Float64Array.of(im),
    unit: "V",
  });
  const one = Float64Array.of(1);
  const product = combine("product", one, complex(1, 2), complex(3, 4));
  expect([product.real[0], product.imaginary![0]]).toEqual([-5, 10]);
  const ratio = combine("ratio", one, complex(-5, 10), complex(3, 4));
  expect([ratio.real[0], ratio.imaginary![0]]).toEqual([1, 2]);
  const mixed = combine("sum", one, complex(1, 2), { ...real(1), real: one });
  expect([mixed.real[0], mixed.imaginary![0]]).toEqual([2, 2]);
});

test("units of results", () => {
  expect(unitOf("product", "V", "A", "s")).toBe("W");
  expect(unitOf("ratio", "V", "V", "Hz")).toBe("");
  expect(unitOf("ratio", "V", "A", "Hz")).toBe("Ω");
  expect(unitOf("derivative", "V", "", "s")).toBe("V/s");
  expect(unitOf("integral", "A", "", "s")).toBe("C");
  expect(unitOf("sum", "V", "A", "s")).toBe("");
});
