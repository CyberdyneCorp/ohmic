/** The currents into pins, for the moving charges of the drawing. */

import { beforeAll, describe, expect, test } from "vitest";
import type {
  SchematicDocument,
  SimulationResult,
  TerminalCurrents,
} from "../../src/contracts";
import { DECKS, EXAMPLES } from "../../src/examples/decks";
import { SCHEMATIC_EXAMPLES } from "../../src/schematic/examples";
import { findCurrents, Recording } from "../../src/schematic/flow/recording";
import {
  livePins,
  pinsOfNet,
  readPieces,
} from "../../src/schematic/flow/tracks";
import { drawOutline } from "../../src/schematic/layout";
import { terminalsOf } from "../../src/schematic/flow/pins";
import { CATALOGUE } from "../../src/schematic/model/catalogue";
import { bitNames, isLogic } from "../../src/schematic/model/logic";
import { newComponent } from "../../src/schematic/model/edit";
import { pinsOf } from "../../src/schematic/model/geometry";
import { netlistOf, readCircuit } from "../../src/schematic/model/netlist";
import { loadWasm, request, simulate } from "./load";

let wasm: Awaited<ReturnType<typeof loadWasm>>;

beforeAll(async () => {
  wasm = await loadWasm();
});

const drawn = (netlist: string, files = {}): SchematicDocument =>
  drawOutline(wasm.outline(request(netlist, { files })), undefined, files).document;

/** A probe at every pin, which is a source of 0 V in the netlist. */
function probed(document: SchematicDocument): SchematicDocument {
  const own = document.components.filter(({ kind }) => !kind.endsWith("probe"));
  const probes = own.flatMap(pinsOf).map(({ at }, index) => ({
    ...newComponent("current-probe"),
    ...{ id: `probe ${index}`, at },
  }));
  return { ...document, components: [...own, ...probes] };
}

/** The current into a pin at each time. Terminals that only measure a voltage are not listed. */
function reader({ terminals, values }: TerminalCurrents) {
  const columns = new Map(
    terminals.map(({ element, index }, at) => [`${element} ${index}`, at]),
  );
  return (names: readonly (readonly [string, number])[], row: number): number =>
    names.reduce((sum, [element, index]) => {
      const column = columns.get(`${element} ${index}`);
      return (
        sum +
        (column === undefined ? 0 : values[row * terminals.length + column]!)
      );
    }, 0);
}

const runs = new Map<string, SimulationResult>();
const kinds = new Set<string>();

/** Netlists whose drawings have parts that nobody draws by hand: blocks, and MOSFETs with a body pin. */
const NETLISTS = [
  "level3_inverter.cir",
  "soi_kink.cir",
  "hicum_speed.cir",
  "hisim2_inverter.cir",
  "hisimhv_switch.cir",
  "hfet_logic.cir",
  "oscillators/wien_bridge.cir",
  "amplifiers/mesfet_common_source.cir",
  "dialects/hspice_amplifier.cir",
];
/** The simulator does not tell the currents of digital parts, so a probe has nothing to agree with. */
const isDigital = ({ components }: SchematicDocument) =>
  components.some(({ kind }) => isLogic(kind));

const CIRCUITS = [
  ...SCHEMATIC_EXAMPLES.filter(({ document }) => !isDigital(document)).map(({ id, document }) => ({
    id,
    read: () => document,
  })),
  ...NETLISTS.map((id) => ({ id, read: () => drawn(DECKS[id]!) })),
];

describe.each(CIRCUITS)("$id", ({ id, read: readDocument }) => {
  test("agrees with a source of 0 V at every pin", () => {
    const circuit = readCircuit(probed(readDocument()));
    const { text, files } = netlistOf(circuit);
    const result = simulate(text, { currents: true, files });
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
    const circuit = readCircuit(probed(readDocument()));
    const [pins, pieces] = [livePins(circuit), readPieces(circuit)];
    // The lines end where a block begins.
    const ends = new Set(
      pins
        .filter(({ pin }) => pin.component.kind === "block")
        .map(({ at }) => at),
    );
    for (const currents of runs.get(id)!.currents) {
      const read = reader(currents);
      const rows = currents.times.length;
      const peak = currents.values.reduce(
        (a, b) => Math.max(a, Math.abs(b)),
        0,
      );
      for (let row = 0; row < rows; row += Math.max(1, Math.floor(rows / 40))) {
        const into = pins.map(({ terminals }) => read(terminals, row));
        const most = into.reduce((a, b) => Math.max(a, Math.abs(b)), 0);
        const sums = new Map<string, number>();
        const add = (at: string, by: number) =>
          sums.set(at, (sums.get(at) ?? 0) + by);
        for (const [{ from, to }, weights] of pieces) {
          const current = [...weights].reduce(
            (sum, [pin, weight]) => sum + weight * into[pin]!,
            0,
          );
          add(from, -current);
          add(to, current);
        }
        for (const [at, sum] of sums) {
          // Inside of an op-amp and at ground, the drawing has no supply.
          if (/ \*|^name:0/.test(at) || ends.has(at)) continue;
          expect(Math.abs(sum), `at ${at}, row ${row}`).toBeLessThan(
            1e-4 * most + 1e-10 + 1e-8 * peak,
          );
        }
      }
    }
  });
});

test.each(SCHEMATIC_EXAMPLES.filter(({ document }) => isDigital(document)))(
  "in $id only the nets of digital parts have unknown currents",
  ({ document }) => {
    const circuit = readCircuit(document);
    const { text, files } = netlistOf(circuit);
    const found = findCurrents(simulate(text, { currents: true, files }));
    if ("reason" in found) throw new Error(found.reason);
    const live = livePins(circuit);
    const pins = live.map(({ terminals }) => terminals);
    const recording = new Recording(found.from, found.set, { pins, nodes: [] });
    const open = circuit.nets.filter((net) => !recording.isBalanced(pinsOfNet(net, live)));
    const isKnown = (net: (typeof open)[number]) => {
      const bits = [...circuit.buses].flatMap(([name, width]) => bitNames(name, width));
      const isBit = bits.includes(circuit.names.get(net) ?? "");
      // Outputs take their current from ground, without a wire in the drawing.
      const isHidden = isBit || circuit.names.get(net) === "0";
      return !isHidden && !net.pins.some(({ component }) => isLogic(component.kind));
    };
    expect(open.filter(isKnown).map((net) => circuit.names.get(net))).toEqual([]);
    // No terminal of a digital part is made up.
    for (const { pin, terminals } of live) {
      if (isLogic(pin.component.kind)) expect(terminals).toEqual([]);
    }
  },
);

test("every kind of part was measured", () => {
  const live = CATALOGUE.filter(({ group }) => group !== "wiring" && group !== "logic").map(
    ({ kind }) => kind,
  );
  expect(live.filter((kind) => !kinds.has(kind))).toEqual([]);
});

/** Transmission lines and code models, whose currents the simulator does not tell. */
const SILENT = /^[aoptuy]/i;

/** Whether an element is a module with digital pins, with bridges like those of `A` and `U`. */
const hasModule = (line: string, text: string): boolean =>
  /^n/i.test(line) && /^\.hdl\s+"?[^\s"]+\.(v|sv|vams)"?\s*$/im.test(text);

/** Whether an instance contains such a part, by the last word of its line. */
function isSilentInside(instance: string, text: string): boolean {
  const lines = text.split("\n").map((line) => line.toLowerCase());
  const name = lines
    .find((line) => line.startsWith(`${instance.toLowerCase()} `))
    ?.trim()
    .split(/\s+/)
    .at(-1);
  const start = lines.findIndex(
    (line) => name !== undefined && line.startsWith(`.subckt ${name} `),
  );
  if (start < 0) return false;
  const body = lines.slice(start + 1);
  return body
    .slice(
      0,
      body.findIndex((line) => line.startsWith(".ends")),
    )
    .some((line) => SILENT.test(line) || hasModule(line, text));
}

/** What makes a `W` a line of HSPICE and not a switch. */
const MATRICES = /\b(rlgcmodel|rlgcfile|umodel|tablemodel)\s*=/i;
const isSilent = (
  { name, values }: SchematicDocument["components"][number],
  text: string,
) =>
  SILENT.test(name) ||
  hasModule(name, text) ||
  (/^w/i.test(name) && MATRICES.test(Object.values(values).join(" ")));
const PAGE_DECKS = EXAMPLES.flatMap(([, entries]) =>
  entries.map(({ path, netlist }) => [path, netlist] as const),
);

test.each(PAGE_DECKS)(
  "the currents of %s cancel at every net of its drawing",
  { timeout: 60_000 },
  (_, { text, files }) => {
    const circuit = readCircuit(drawn(text, files));
    const found = findCurrents(
      simulate(netlistOf(circuit).text, { currents: true, files }),
    );
    if ("reason" in found) return expect(text).not.toMatch(/^\.(tran|op)\b/im);
    const live = livePins(circuit);
    const pins = live.map(({ terminals }) => terminals);
    const recording = new Recording(found.from, found.set, { pins, nodes: [] });
    const open = circuit.nets.filter(
      (net) => !recording.isBalanced(pinsOfNet(net, live)),
    );
    // Models inside of a subcircuit can have a connection with ground.
    const isExplained = (net: (typeof open)[number]) =>
      circuit.names.get(net) === "0" ||
      net.pins.some(
        ({ component }) =>
          isSilent(component, text) || isSilentInside(component.name, text),
      );
    expect(
      open
        .filter((net) => !isExplained(net))
        .map((net) => circuit.names.get(net)),
    ).toEqual([]);
  },
);
