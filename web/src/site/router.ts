/**
 * The address decides between the page and the simulator. Both live in one
 * document, because GitHub Pages only serves files. `public/route.js` does the
 * same before the page is drawn for the first time.
 */

export type Route =
  | { view: "page" }
  | { view: "simulator"; options: URLSearchParams };

const SIMULATOR = "#/simulator";

export function parseRoute(hash: string): Route {
  const [path = "", query = ""] = hash.split("?", 2);
  if (path !== SIMULATOR) return { view: "page" };
  return { view: "simulator", options: new URLSearchParams(query) };
}

export function simulatorAddress(options: Record<string, string> = {}): string {
  const query = new URLSearchParams(options).toString();
  return query ? `${SIMULATOR}?${query}` : SIMULATOR;
}
