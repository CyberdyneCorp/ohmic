/** Keeps `src/fixtures` equal to what the simulator gives now. */

import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { beforeAll, expect, test } from "vitest";
import type { Waveform } from "../../src/contracts";
import { FIXTURE_NAMES, type FixtureName } from "../../src/fixtures";
import { example, loadWasm, request, root, simulate } from "./load";

const CURVES = `Output characteristics of a MOSFET
M1 d g 0 0 nch w=10u l=1u
Vds d 0 0
Vgs g 0 0
.model nch nmos(level=1 vto=0.7 kp=110u lambda=0.04)
.dc vds 0 5 0.1 vgs 1 3 0.5
.print dc i(vds)
.end
`;

const SWEEP = `RC low-pass filter at three resistances
.param r=1k
V1 in 0 dc 0 ac 1 pulse(0 1 100u 1u 1u 1m 2m)
R1 in out {r}
C1 out 0 100n
.step param r list 500 1k 2k
.tran 10u 2m
.ac dec 20 10 100k
.meas ac corner when vdb(out)=-3.0103
.save v(in) v(out)
.end
`;

const PULL = `Load-pull of an ideal transistor at three supplies
.param vcc=5
V1 in 0 portnum 1 z0 50 pwr 20m freq 1g
Rin in 0 50
Bd d 0 i=0.1*(1+v(in))+10*(max(v(d)-{2*vcc},0)+min(v(d),0))
Lc vdd d 1m
Cout d out 1m
Vdd vdd 0 {vcc}
V2 out 0 portnum 2 z0 50
.step param vcc list 5 6 7
* Three iterations are too few for some points.
.loadpull V2 V1 polar 6 0 1 18 0 340 fund=1g harmonics=5 iterations=3 search=0
.end
`;

const DECKS: Record<FixtureName, string> = {
  "rc-step": example("rc_step.cir"),
  rectifier: example("rectifier.cir"),
  distortion: example("distortion.cir"),
  amplifier: example("common_emitter.cir"),
  resonance: example("rlc_resonance.cir"),
  noise: example("noise.cir"),
  "transistor-curves": CURVES,
  "step-sweep": SWEEP,
  "load-pull": readFileSync(join(root, "examples/periodic/load_pull.cir"), "utf8"),
  "load-pull-steps": PULL,
  ports: example("filter_ports.cir"),
  failed: "Two sources that disagree\nV1 a 0 1\nV2 a 0 2\nR1 a 0 1k\n.op\n.end\n",
};

const REPORT = {
  text: "Mistakes\nV1 in 0 5\nR1 in out 4k7\nD1 out 0 missing\n.include load.inc\n.tran 1u 1m\n.width out=80\n.end\n",
  files: { "load.inc": "* The load\nC1 out 0 1u oops=2\n" },
};

let wasm: Awaited<ReturnType<typeof loadWasm>>;

beforeAll(async () => {
  wasm = await loadWasm();
});

const file = (name: string) => join(root, "web/src/fixtures", `${name}.json`);

/** Writes numbers with 9 digits, and waveforms as plain lists. */
function store(value: unknown): string {
  const replace = (_key: string, value: unknown) => {
    if (value instanceof Float64Array) return Array.from(value);
    return typeof value === "number" ? Number(value.toPrecision(9)) : value;
  };
  return `${JSON.stringify(value, replace)}\n`;
}

/** Everything but the numbers of the waveforms, whose last digits may differ. */
function outline(text: string): unknown {
  return JSON.parse(text, (key, value) => {
    if (key === "real" || key === "imaginary") return (value as Waveform["real"] | null)?.length;
    return typeof value === "number" ? Number(value.toPrecision(5)) : value;
  });
}

function compare(name: string, value: unknown): void {
  const text = store(value);
  if (process.env["UPDATE_FIXTURES"]) writeFileSync(file(name), text);
  const stored = readFileSync(file(name), "utf8");
  expect(outline(text), "run `npm run fixtures`").toEqual(outline(stored));
}

test.for(FIXTURE_NAMES)("%s", (name) => {
  const { currents, notes, ...result } = simulate(DECKS[name]);
  expect([currents, notes]).toEqual([[], []]);
  expect(result.status).toBe(name === "failed" ? "failed" : "done");
  compare(name, result);
});

test("report", () => {
  const report = wasm.check(request(REPORT.text, { files: REPORT.files }));
  compare("report", { netlist: REPORT, report });
});
