/**
 * Results as comma-separated text, in the format of `ohmic run -o`: one line
 * with names, numbers that read back exactly, and `re(name)`, `im(name)` for
 * complex values.
 */

import type { SimulationResult, WaveformSet } from "../../contracts";

export interface Table {
  title: string;
  head: string[];
  rows: (string | number)[][];
}

/** Rows that make one piece of text; a million at once would need much memory. */
const CHUNK = 5000;

function field(value: string | number): string {
  const text = String(value);
  return /[",\n\r]/.test(text) ? `"${text.replaceAll('"', '""')}"` : text;
}

const line = (values: (string | number)[]) => `${values.map(field).join(",")}\n`;

export function tableCsv({ head, rows }: Table): string {
  return [head, ...rows].map(line).join("");
}

/** The pieces of a file with all waveforms of a set. */
export function waveformCsv(set: WaveformSet): string[] {
  const columns: { name: string; values: Float64Array }[] = [];
  const scales = [...(set.scale ? [set.scale] : []), ...set.outer];
  for (const { name, real } of scales) columns.push({ name, values: real });
  const isComplex = set.waves.some(({ imaginary }) => imaginary !== null);
  for (const { name, real, imaginary } of set.waves) {
    if (!isComplex) columns.push({ name, values: real });
    else {
      columns.push({ name: `re(${name})`, values: real });
      columns.push({ name: `im(${name})`, values: imaginary ?? new Float64Array(set.length) });
    }
  }
  const pieces = [line(columns.map(({ name }) => name))];
  for (let from = 0; from < set.length; from += CHUNK) {
    let text = "";
    for (let row = from; row < Math.min(from + CHUNK, set.length); row++) {
      text += `${columns.map(({ values }) => values[row]).join(",")}\n`;
    }
    pieces.push(text);
  }
  return pieces;
}

/** A name for each set: the analysis, and the point of the sweep if there are several. */
export function setName({ points }: SimulationResult, set: WaveformSet): string {
  const label = points[set.point]?.label;
  return label ? `${set.name} (${label})` : set.name;
}
