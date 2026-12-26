/** The currents into pins, for the moving charges of the drawing. */

import { beforeAll, describe, expect, test } from "vitest";
import type { SchematicDocument, SimulationResult, TerminalCurrents } from "../../src/contracts";
import { SCHEMATIC_EXAMPLES } from "../../src/schematic/examples";
import { livePins, readPieces } from "../../src/schematic/flow/tracks";
import { terminalsOf } from "../../src/schematic/flow/pins";
import { CATALOGUE } from "../../src/schematic/model/catalogue";
import { newComponent } from "../../src/schematic/model/edit";
import { pinsOf } from "../../src/schematic/model/geometry";
import { netlistOf, readCircuit } from "../../src/schematic/model/netlist";
import { loadWasm, simulate } from "./load";

beforeAll(async () => {
  await loadWasm();
});

/** A probe at every pin, which is a source of 0 V in the netlist. */
function probed(document: SchematicDocument): SchematicDocument {
  const own = document.components.filter(({ kind }) => !kind.endsWith("probe"));
  const probes = own.flatMap(pinsOf).map(({ at }, index) => ({
    ...newComponent("current-probe"),
    ...{ id: `probe ${index}`, at },
  }));
  return { ...document, components: [...own, ...probes] };
}

/** The current into a pin at each time. */
function reader({ terminals, values }: TerminalCurrents) {
  const columns = new Map(terminals.map(({ element, index }, at) => [`${element} ${index}`, at]));
  return (names: readonly (readonly [string, number])[], row: number): number =>
    names.reduce((sum, [element, index]) => {
      const column = columns.get(`${element} ${index}`);
      if (column === undefined) throw new Error(`no current into ${element} ${index}`);
      return sum + values[row * terminals.length + column]!;
    }, 0);
}

const runs = new Map<string, SimulationResult>();
const kinds = new Set<string>();

describe.each(SCHEMATIC_EXAMPLES)("$id", ({ id, document }) => {
  const circuit = readCircuit(probed(document));

  test("agrees with a source of 0 V at every pin", () => {
    const result = simulate(netlistOf(circuit).text, { currents: true });
    runs.set(id, result);
    expect(result.currents.length).toBeGreaterThan(0);
    for (const currents of result.currents) {
      const set = result.sets.find((one) => one.id === currents.table)!;
      expect(currents.times).toHaveLength(set.length);
      const read = reader(currents);
      for (const { target, signal } of circuit.probes) {
        if (!target) continue;
        const names = terminalsOf(target.component, target.pin);
        if (names.length === 0) continue;
        kinds.add(target.component.kind);
        const wave = set.waves.find(({ name }) => name === signal)!.real;
        const most = wave.reduce((a, b) => Math.max(a, Math.abs(b)), 0);
        let worst = 0;
        for (let row = 0; row < set.length; row++) {
          worst = Math.max(worst, Math.abs(read(names, row) - wave[row]!));
        }
        expect(worst, `${signal} of ${most}`).toBeLessThan(1e-3 * most + 1e-9);
      }
    }
  });

  test("the currents cancel at every point of the drawing", () => {
    const [pins, pieces] = [livePins(circuit), readPieces(circuit)];
    for (const currents of runs.get(id)!.currents) {
      const read = reader(currents);
      const rows = currents.times.length;
      for (let row = 0; row < rows; row += Math.max(1, Math.floor(rows / 40))) {
        const into = pins.map(({ terminals }) => read(terminals, row));
        const most = into.reduce((a, b) => Math.max(a, Math.abs(b)), 0);
        const sums = new Map<string, number>();
        const add = (at: string, by: number) => sums.set(at, (sums.get(at) ?? 0) + by);
        for (const [{ from, to }, weights] of pieces) {
          const current = [...weights].reduce((sum, [pin, weight]) => sum + weight * into[pin]!, 0);
          add(from, -current);
          add(to, current);
        }
        for (const [at, sum] of sums) {
          // Inside of an op-amp and at ground, the drawing has no supply.
          if (/ \*|^name:0/.test(at)) continue;
          expect(Math.abs(sum), `at ${at}, row ${row}`).toBeLessThan(1e-4 * most + 1e-10);
        }
      }
    }
  });
});

test("every kind of part was measured", () => {
  const live = CATALOGUE.filter(({ group }) => group !== "wiring").map(({ kind }) => kind);
  expect(live.filter((kind) => !kinds.has(kind))).toEqual([]);
});
