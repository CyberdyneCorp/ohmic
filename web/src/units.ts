/** Numbers as an instrument shows them. */

const PREFIXES = ["f", "p", "n", "µ", "m", "", "k", "M", "G", "T"];
const NO_PREFIX = PREFIXES.indexOf("");

/** Such as `4.7 kΩ` or `632.1 mV`, with `digits` significant digits. */
export function engineering(value: number, unit = "", digits = 4): string {
  if (!Number.isFinite(value)) return String(value);
  if (value === 0) return `0 ${unit}`.trim();
  // Rounding first turns 999.96 m into 1.000 and not into 1000 m.
  const [mantissa = "0", power = "0"] = value.toExponential(digits - 1).split("e");
  const step = Math.floor(Number(power) / 3);
  const prefix = PREFIXES[step + NO_PREFIX];
  if (prefix === undefined) return `${mantissa}e${Number(power)} ${unit}`.trim();
  const shift = Number(power) - step * 3;
  const number = (Number(mantissa) * 10 ** shift).toFixed(Math.max(digits - 1 - shift, 0));
  return `${number} ${prefix}${unit}`.trim();
}
