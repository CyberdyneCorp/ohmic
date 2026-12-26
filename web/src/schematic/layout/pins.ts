/** On which side of a block its pins go, by what their names say. */

import type { Sides } from "../model/block";

export interface NamedPin {
  /** Different from all others. */
  name: string;
  /** The name of the port, which a list of nodes shares. */
  port: string;
}

const OUTPUT = /^(n?q(b|n|bar|\d*)|nout|o(ut\w*|\d*)|\w*out|y\d*|z|out[+-]|2[+-])$/i;
const SUPPLY = /^(v[cd][cd]\w*|vp|vs?\+|v(pos|plus)|avdd|dvdd|\+vs?|vbat)$/i;
const RETURN = /^(v(ss|ee|n|neg|minus)|vs?-|-vs?|a?gnd\w*|0|com|ref|vref_gnd)$/i;

const FIXED: Record<string, Record<string, number>> = {
  q: { b: 0, s: 1, c: 2, e: 3 },
  m: { g: 0, tj: 1, tc: 1, d: 2, s: 3 },
};

const [LEFT, RIGHT, TOP, BOTTOM] = [0, 1, 2, 3];

export function blockSides(letter: string, pins: NamedPin[]): Sides {
  if (pins.length === 2) return [[pins[0]?.name ?? ""], [pins[1]?.name ?? ""], [], []];
  const fixed = FIXED[letter];
  const sideOf = ({ name, port }: NamedPin): number => {
    if (fixed) return fixed[name] ?? RIGHT;
    if (OUTPUT.test(port)) return RIGHT;
    if ((letter === "x" || letter === "u") && SUPPLY.test(port)) return TOP;
    if ((letter === "x" || letter === "u") && RETURN.test(port)) return BOTTOM;
    return LEFT;
  };
  const sides: Sides = [[], [], [], []];
  for (const pin of pins) sides[sideOf(pin)]?.push(pin.name);
  // Without a name that tells an output, half of them go to the other side.
  const [left, right] = sides;
  if (right.length === 0 && left.length > 1) right.push(...left.splice(Math.ceil(left.length / 2)));
  if (left.length === 0 && right.length > 1) left.push(...right.splice(0, right.length >> 1));
  return [left, right, sides[TOP] ?? [], sides[BOTTOM] ?? []];
}
