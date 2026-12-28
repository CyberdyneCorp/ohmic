/** The numbers of a result beside those of the netlist as it is in the text. */

import type { SimulationResult } from "../contracts";
import { h } from "../dom";
import { readings } from "../workbench/readings/tables";

/** More would hide what a step is about. */
const MOST = 8;

type Row = [name: string, before: string, after: string];

/** By name, for circuits without a sweep. */
function valuesOf(result: SimulationResult): Map<string, string> {
  const tables = result.points.length > 1 ? [] : readings(result).filter(({ head }) => head.length === 2);
  return new Map(tables.flatMap(({ shown }) => shown.map(([name = "", value = ""]) => [name, value] as const)));
}

/** Those that changed; all if none did, since that may be the point. */
export function changedNumbers(before: SimulationResult | null, after: SimulationResult): Row[] {
  const old = before ? valuesOf(before) : new Map<string, string>();
  const rows = [...valuesOf(after)].map(([name, value]): Row => [name, old.get(name) ?? "", value]);
  const changed = rows.filter(([, was, is]) => was !== is);
  return (changed.length > 0 ? changed : rows).slice(0, MOST);
}

export function numbers(before: SimulationResult | null, after: SimulationResult): HTMLElement | null {
  const rows = changedNumbers(before, after);
  if (rows.length === 0) return null;
  const head = ["", "In the text", "Now"].map((name) => (name === "" ? h("td") : h("th", { scope: "col" }, name)));
  const body = rows.map(([name, was, is]) =>
    h("tr", {}, h("th", { scope: "row" }, name), h("td", {}, was || "–"), h("td", {}, is)),
  );
  return h("table", { class: "step-numbers" }, h("thead", {}, h("tr", {}, ...head)), h("tbody", {}, ...body));
}
