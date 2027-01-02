/** Scenes for tests: a result with a view of it. */

import type { SimulationResult, Waveform } from "../contracts";
import { tablesOf } from "./model/curves";
import { type Scene, sceneOf } from "./model/scene";
import { firstState, type State, VIEWS, type ViewName } from "./model/state";

export function sceneFrom(
  result: SimulationResult,
  { table: key, view, ...state }: Partial<State> & { view?: ViewName } = {},
): Scene {
  const tables = tablesOf(result);
  const table = tables.find((table) => table.key === key) ?? tables.find(({ kind }) => kind !== "values");
  if (!table) throw new Error("no such table");
  const scene = sceneOf({ ...firstState(), ...state }, table, view ?? VIEWS[table.kind][0], false);
  if (!scene) throw new Error("no scene");
  return scene;
}

export function wave(name: string, values: Iterable<number>, more: Partial<Waveform> = {}): Waveform {
  const real = Float64Array.from(values);
  return { name, quantity: "voltage", unit: "V", real, imaginary: null, requested: false, ...more };
}

/** A result with one table. */
export function resultOf(name: string, scale: Waveform, waves: Waveform[]): SimulationResult {
  const set = { id: 0, point: 0, analysis: 0, name, scale, outer: [], waves, length: scale.real.length };
  return {
    run: 1,
    status: "done",
    message: null,
    title: "Test",
    diagnostics: [],
    notes: [],
    analyses: [],
    progress: { fraction: 1, point: 0, analysis: 0, fallback: null },
    points: [{ index: 0, label: "", values: [], error: null, analyses: [] }],
    sets: [{ ...set, complete: true }],
    currents: [],
  };
}

export const seconds = (values: Iterable<number>): Waveform =>
  wave("time", values, { quantity: "time", unit: "s" });

export const hertz = (values: Iterable<number>): Waveform =>
  wave("frequency", values, { quantity: "frequency", unit: "Hz" });
