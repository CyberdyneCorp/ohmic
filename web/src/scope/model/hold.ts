/** Keeps scales still while results of the same circuit follow each other quickly. */

import type { Range } from "./axis";

/** What a scale has to show, given what the signals have now. `key` names the scale. */
export type Hold = (key: string, range: Range) => Range;

/** Scales follow the signals. */
export const follow: Hold = (_key, range) => range;

/** Scales show everything that they showed since the first call, so they never shrink. */
export function holding(): Hold {
  const known = new Map<string, Range>();
  return (key, [low, high]) => {
    const before = known.get(key) ?? [low, high];
    const range: Range = [Math.min(before[0], low), Math.max(before[1], high)];
    known.set(key, range);
    return range;
  };
}
