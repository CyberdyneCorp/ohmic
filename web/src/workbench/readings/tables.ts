/** The numbers of a result that are not waveforms, as tables. */

import type { FourierResult, OperatingValue, SimulationResult } from "../../contracts";
import { operatingPoint } from "../../contracts";
import { engineering } from "../../units";
import type { Table } from "./csv";

/** A table with its numbers as they are, and with the text to show for them. */
export interface Reading extends Table {
  shown: string[][];
}

function reading(title: string, head: string[], rows: { exact: string | number; shown: string }[][]): Reading {
  return {
    ...{ title, head },
    rows: rows.map((row) => row.map(({ exact }) => exact)),
    shown: rows.map((row) => row.map(({ shown }) => shown)),
  };
}

const text = (value: string) => ({ exact: value, shown: value });
const number = (value: number, unit = "") => ({ exact: value, shown: engineering(value, unit) });

export function readings(result: SimulationResult): Reading[] {
  const all = [...operating(result), ...measurements(result), ...harmonics(result)];
  return all.filter(({ rows }) => rows.length > 0);
}

/** One column for each point of the sweep. */
function operating(result: SimulationResult): Reading[] {
  const points = result.points.map(({ index, label }) => ({ label, values: operatingPoint(result, index) }));
  const filled = points.filter(({ values }) => values.length > 0);
  const [first] = filled;
  if (!first) return [];
  const head = ["Signal", ...filled.map(({ label }) => label || "Value")];
  const rows = first.values.map(({ name }) => [
    text(name),
    ...filled.map(({ values }) => operatingCell(values.find((value) => value.name === name))),
  ]);
  return [reading("Operating point", head, rows)];
}

function operatingCell(value: OperatingValue | undefined) {
  return value ? number(value.value, value.unit) : text("");
}

/** One row for each measurement, and one column for each point of the sweep. */
function measurements({ points, analyses }: SimulationResult): Reading[] {
  const rows = analyses.flatMap((_, analysis) => {
    const byPoint = points.map((point) => point.analyses[analysis]?.measurements ?? []);
    const names = [...new Set(byPoint.flatMap((found) => found.map(({ name }) => name)))];
    return names.map((name) => [
      text(name),
      ...byPoint.map((found) => {
        const measured = found.find((other) => other.name === name);
        return measured?.value == null ? text(measured?.error ?? "") : number(measured.value);
      }),
    ]);
  });
  return [reading("Measurements", ["Name", ...points.map(({ label }) => label || "Value")], rows)];
}

function harmonics({ points }: SimulationResult): Reading[] {
  return points.flatMap(({ label, analyses }) =>
    analyses.flatMap(({ fourier }) => fourier.map((result) => harmonicsTable(result, label))),
  );
}

function harmonicsTable(result: FourierResult, label: string): Reading {
  const { signal, frequency, dc, distortion, error } = result;
  const title = `Harmonics of ${signal}${label ? ` (${label})` : ""}`;
  const head = ["Harmonic", "Frequency", "Magnitude", "Relative", "Phase"];
  if (error !== null) return reading(title, ["Problem"], [[text(error)]]);
  const first = result.harmonics[0]?.magnitude ?? 0;
  const rows = result.harmonics.map(({ frequency, magnitude, phase }, index) => {
    const share = first === 0 ? Number.NaN : (100 * magnitude) / first;
    return [
      text(String(index + 1)),
      number(frequency, "Hz"),
      number(magnitude),
      { exact: share, shown: Number.isNaN(share) ? "" : `${share.toPrecision(4)} %` },
      { exact: phase, shown: `${phase.toFixed(1)}°` },
    ];
  });
  const none = text("");
  const total = distortion === null ? "no fundamental" : `${distortion.toPrecision(4)} %`;
  return reading(title, head, [
    [text("DC"), number(0, "Hz"), number(dc), none, none],
    ...rows,
    [text("THD"), number(frequency, "Hz"), none, { exact: distortion ?? "", shown: total }, none],
  ]);
}
