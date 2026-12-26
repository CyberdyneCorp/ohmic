/** Numbers as a netlist writes them. */

const SUFFIXES: [size: number, suffix: string][] = [
  [1e9, "g"],
  [1e6, "meg"],
  [1e3, "k"],
  [1, ""],
  [1e-3, "m"],
  [1e-6, "u"],
  [1e-9, "n"],
  [1e-12, "p"],
  [1e-15, "f"],
];

/** Such as `4.7k`, with up to three digits. */
export function spice(value: number): string {
  const rounded = Number(value.toPrecision(3));
  const [size, suffix] = SUFFIXES.find(([size]) => Math.abs(rounded) >= size) ?? [1, ""];
  return `${Number((rounded / size).toPrecision(3))}${suffix}`;
}
