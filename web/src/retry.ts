/** Tries a download again by itself: a short change of the network, as between two access points, ends all that are under way. */

/** Milliseconds before each new attempt. */
export const PAUSES: readonly number[] = [500, 1500, 4000];

/** What `load` gives, or its last error if every attempt failed. */
export async function persistently<Value>(load: () => Promise<Value>, pauses = PAUSES): Promise<Value> {
  for (const pause of pauses) {
    try {
      return await load();
    } catch {
      await new Promise((resolve) => setTimeout(resolve, pause));
    }
  }
  return load();
}
