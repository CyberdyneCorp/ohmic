/** Files of what is on the screen. */

import { writeStates } from "./dsp/states";
import type { Table } from "./model/curves";
import type { Block, Plot, Trace } from "./views/plot";

const quoted = (text: string) => (/[",\n\r]/.test(text) ? `"${text.replaceAll('"', '""')}"` : text);

const named = (name: string, unit: string) => (unit ? `${name} (${unit})` : name);

/** All points of the visible curves, not only those on the screen, step by step. */
export function csvOf(plot: Plot, table: Table): string {
  const blocks = blocksOf(plot, table);
  const steps = blocks.some(({ step }) => step !== "");
  const [first] = blocks;
  if (!first) return "";
  const lines = [[...(steps ? ["step"] : []), ...first.columns.map(({ name }) => name)].map(quoted).join(",")];
  for (const { step, columns } of blocks) {
    const start = steps ? `${quoted(step)},` : "";
    const length = Math.max(0, ...columns.map(({ values }) => values.length));
    for (let row = 0; row < length; row++) {
      lines.push(start + columns.map(({ values }) => cell(values[row])).join(","));
    }
  }
  return `${lines.join("\n")}\n`;
}

function blocksOf(plot: Plot, table: Table): Block[] {
  if (plot.kind === "smith") return plot.blocks();
  return plot.kind === "image" ? [imageBlock(plot)] : curveBlocks(plot, table);
}

const cell = (value: number | string | undefined) =>
  value === undefined || (typeof value === "number" && !Number.isFinite(value)) ? "" : String(value);

/** The values of a bus at every point, in its radix. Of points at one time the last one has the change. */
function busCells({ x, digital }: Trace): string[] {
  const { states, radix } = digital!;
  let [index, text] = [-1, ""];
  return Array.from(x, (time, row) => {
    let next = states.at(time);
    if (x[row + 1] === time && next > 0 && states.times[next] === time) next--;
    if (next !== index) [index, text] = [next, writeStates(states.value(next), radix)];
    return text;
  });
}

/** Axes with equal steps are the same when their ends are. */
const isSame = (a: Float64Array, b: Float64Array) =>
  a === b || (a.length === b.length && a[1] === b[1] && a[a.length - 1] === b[b.length - 1]);

function curveBlocks(plot: Extract<Plot, { kind: "lines" | "plane" }>, table: Table): Block[] {
  const traces: { trace: Trace; title: string }[] =
    plot.kind === "lines"
      ? plot.panes.flatMap(({ traces, title }) => traces.map((trace) => ({ trace, title })))
      : plot.traces.filter(({ dashed }) => !dashed).map((trace) => ({ trace, title: "" }));
  const several = plot.kind === "lines" && plot.panes.length > 1;
  // A kept run comes after the present one, as steps with its name.
  const runs = [undefined, ...new Set(traces.flatMap(({ trace }) => trace.kept ?? []))];
  const labels = runs.flatMap((kept) => {
    const steps = new Set(traces.filter(({ trace }) => trace.kept === kept).map(({ trace }) => trace.step));
    const ordered = kept === undefined ? table.curves.map(({ label }) => label) : [...steps];
    return ordered.map((step) => ({ kept, step }));
  });
  const blocks = labels.flatMap(({ kept, step: label }) => {
    const mine = traces.filter(({ trace }) => trace.step === label && trace.kept === kept);
    if (mine.length === 0) return [];
    const step = [kept, label].filter(Boolean).join(", ") || (runs.length > 1 ? "now" : "");
    if (plot.kind === "plane") {
      // Each curve of a plane has its own horizontal values.
      const columns = mine.flatMap(({ trace }) => [
        { name: named(`${plot.xTitle} for ${trace.name}`, plot.xUnit), values: trace.x },
        { name: named(trace.name, trace.unit), values: trace.y },
      ]);
      const { scale } = table;
      const curve = table.curves.find((one) => one.label === label);
      const whole = scale && curve?.x.length === mine[0]!.trace.x.length;
      const axis = whole ? [{ name: named(scale.name, scale.unit), values: curve.x }] : [];
      return [{ step, columns: [...axis, ...columns] }];
    }
    const { title, unit } = plot.axis;
    // Spectra of different ranges have different frequencies.
    const axes = mine
      .map(({ trace }) => trace.x)
      .filter((x, index, all) => all.findIndex((other) => isSame(other, x)) === index);
    const columns = axes.flatMap((x) => [
      { name: named(title, unit), values: x },
      ...mine
        .filter(({ trace }) => isSame(trace.x, x))
        .map(({ trace, title }) => ({
          name: named(several && title ? `${trace.name} ${title.toLowerCase()}` : trace.name, trace.unit),
          values: trace.y.length === 0 && trace.digital ? busCells(trace) : trace.y,
        })),
    ]);
    return [{ step, columns }];
  });
  return blocks.map((block) => (runs.length > 1 ? inOrderOf(blocks[0]!, block) : block));
}

/** A kept run may lack a signal, whose cells stay empty. */
const inOrderOf = ({ columns: wanted }: Block, { step, columns }: Block): Block => ({
  step,
  columns:
    columns.length === wanted.length
      ? columns
      : wanted.map(({ name }) => columns.find((column) => column.name === name) ?? { name, values: [] }),
});

/** One row for each spectrum, one column for each frequency. */
function imageBlock({ times, bins, binWidth, levels, unit }: Extract<Plot, { kind: "image" }>): Block {
  const columns = Array.from({ length: bins }, (_, bin) => ({
    name: `${Number((bin * binWidth).toPrecision(9))} Hz (${unit})`,
    values: Float64Array.from(times, (_, time) => levels[time * bins + bin]!),
  }));
  return { step: "", columns: [{ name: "Time (s)", values: times }, ...columns] };
}

/** Hands a file to the user. */
export function save(name: string, content: Blob): void {
  const address = URL.createObjectURL(content);
  const link = document.createElement("a");
  link.href = address;
  link.download = name;
  link.click();
  setTimeout(() => URL.revokeObjectURL(address), 10_000);
}
