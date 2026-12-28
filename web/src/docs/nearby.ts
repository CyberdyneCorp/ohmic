/** Runs each netlist once when it comes into view. */

import type { Circuit } from "./circuit";

/** A little ahead, so that the result is there when somebody has read the netlist. */
const MARGIN = "0px 0px 20% 0px";

/** Whether somebody pays for what the page loads, or wants less of it. */
function savesData(): boolean {
  const { connection } = navigator as Navigator & { connection?: { saveData?: boolean } };
  return connection?.saveData === true || matchMedia("(prefers-reduced-data: reduce)").matches;
}

/** The page itself loads first. */
export function whenIdle(action: () => void): void {
  const wait = () => ("requestIdleCallback" in globalThis ? requestIdleCallback(action) : setTimeout(action, 200));
  if (document.readyState === "complete") wait();
  else addEventListener("load", wait, { once: true });
}

export function runWhenSeen(circuits: Circuit[]): void {
  const isAble = typeof WebAssembly === "object" && typeof IntersectionObserver === "function";
  if (circuits.length === 0 || !isAble || savesData()) return;
  const byNetlist = new Map(circuits.map((circuit) => [circuit.figure.querySelector("pre") as Element, circuit]));
  const observer = new IntersectionObserver(
    (entries) => {
      for (const { target, isIntersecting } of entries) {
        const circuit = byNetlist.get(target);
        // Whoever scrolls past it does not want to wait for it.
        if (!isIntersecting) circuit?.giveUpWaiting();
        else if (circuit && !circuit.hasRun) void circuit.run("page");
      }
    },
    { rootMargin: MARGIN },
  );
  whenIdle(() => byNetlist.forEach((_, netlist) => observer.observe(netlist)));
}
