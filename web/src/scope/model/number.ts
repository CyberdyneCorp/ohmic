/** Numbers that a user types. */

const FACTORS: Record<string, number> = {
  f: 1e-15,
  p: 1e-12,
  n: 1e-9,
  u: 1e-6,
  µ: 1e-6,
  m: 1e-3,
  "": 1,
  k: 1e3,
  meg: 1e6,
  g: 1e9,
  t: 1e12,
};

/**
 * A number such as `4.7k` or `2meg`; a unit may follow. Unlike in netlists, a
 * capital `M` is mega: these are frequencies, and nobody means millihertz.
 */
export function parseNumber(text: string): number | null {
  const match = /^([+-]?(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?)\s*(meg|[fpnuµmkgt]?)(?:hz|v|a|s)?$/i.exec(
    text.trim(),
  );
  if (!match) return null;
  const prefix = match[2]!;
  return Number(match[1]) * (prefix === "M" ? 1e6 : FACTORS[prefix.toLowerCase()]!);
}
