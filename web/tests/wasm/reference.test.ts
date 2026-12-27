/** What the editor suggests and explains must exist in the simulator. */

import { beforeAll, describe, expect, test } from "vitest";
import { ANALYSIS_NAMES, COMMANDS, OPTIONS } from "../../src/editor/reference/commands";
import { ELEMENTS, SOURCE_WORDS, WAVEFORMS } from "../../src/editor/reference/elements";
import { CONSTANTS, FUNCTIONS, RANDOM_FUNCTIONS } from "../../src/editor/reference/functions";
import { MODELS } from "../../src/editor/reference/models";
import { loadWasm, simulate } from "./load";

beforeAll(async () => {
  await loadWasm();
});

/** Everything that the simulator says about a netlist. */
function messages(...lines: string[]): string {
  const result = simulate(["t", ...lines, ""].join("\n"), { files: FILES });
  const errors = result.points.flatMap(({ error, analyses }) => [error, ...analyses.map((a) => a.error)]);
  return [...result.diagnostics.map(({ message }) => message), ...errors].filter(Boolean).join("\n");
}

const UNKNOWN =
  /unknown parameter|no parameter|has no effect|not supported|there is no statement|no option|not a function|unknown function|no function|does not affect/;

const BIAS = ["V1 a 0 1", "R1 a 0 1", ".op"];
/** An element for each type of model, or for one parameter of it, so that the simulator reads the card. */
const USERS: Record<string, string> = {
  ...{ d: "D1 a 0 x", npn: "Q1 a a 0 x", pnp: "Q1 a a 0 x", njf: "J1 a 0 0 x", pjf: "J1 a 0 0 x" },
  ...{ nmf: "Z1 a 0 0 x", pmf: "Z1 a 0 0 x" },
  ...{ nmos: "M1 a a 0 0 x", pmos: "M1 a a 0 0 x", sw: "S1 a 0 a 0 x", csw: "W1 a 0 V1 x" },
  ...{ vswitch: "S1 a 0 a 0 x", iswitch: "W1 a 0 V1 x" },
  ...{ vdmos: "M1 a a 0 x", vdmosn: "M1 a a 0 x", vdmosp: "M1 a a 0 x" },
  ...{ r: "R2 a 0 x l=1u w=1u", res: "R2 a 0 x l=1u w=1u", c: "C2 a 0 x l=1u w=1u", cap: "C2 a 0 x l=1u w=1u" },
  ...{ l: "L2 a b 1u x\nR9 b 0 1", ind: "L2 a b 1u x\nR9 b 0 1" },
  ...{ ltra: "O1 a 0 b 0 x\nR9 b 0 1", urc: "U1 a b 0 x l=1\nR9 b 0 1" },
  ...{ txl: "Y1 a 0 b 0 x\nR9 b 0 1", cpl: "P1 a b 0 c d 0 x\nR9 b 0 1" },
  ...{ d_buffer: "A1 i o x", d_inverter: "A1 i o x", d_tristate: "A1 i j o x", d_source: "A1 [o] x" },
  ...{ d_dff: "A1 i j null null o null x", d_dlatch: "A1 i j null null o null x" },
  ...{ adc_bridge: "A1 [a] [o] x", dac_bridge: "A1 [i] [o] x", summer: "A1 [a a] o x" },
  ...{ gain: "A1 a o x", limit: "A1 a o x", s_xfer: "A1 a o x", mult: "A1 [a a] o x", divide: "A1 a a o x" },
  ...{ climit: "A1 a a 0 o x", ilimit: "A1 a a 0 o x", pwl: "A1 a o x", hyst: "A1 a o x", slew: "A1 a o x" },
  ...{ multi_input_pwl: "A1 [a 0 a 0] (o 0) x", int: "A1 a o x", d_dt: "A1 a o x", delay: "A1 a o a x" },
  "delay delay": "A1 a o null x",
  ...{ d_jkff: "A1 i j c null null o null x", d_srff: "A1 i j c null null o null x" },
  ...{ d_tff: "A1 i j null null o null x", d_srlatch: "A1 i j c null null o null x" },
  ...{ d_pullup: "A1 o x", d_pulldown: "A1 o x", d_open_c: "A1 i o x", d_open_e: "A1 i o x", d_fdiv: "A1 i o x" },
  ...{ d_genlut: "A1 [i] [o] x", d_state: "A1 [i] c null [o] x", d_ram: "A1 [i] [o] [j] w [s] x" },
  ...{ d_osc: "A1 a o x", d_pwm: "A1 a o x", d_to_real: "A1 i null o x", real_delay: "A1 i c o x" },
  ...{ real_gain: "A1 i o x", real_to_v: "A1 i o x" },
  ...{ astate: "A1 a o x", pwlts: "A1 o x", filesource: "A1 [o] x", xfer: "A1 a o x" },
  ...{ table2d: "A1 a a o x\nR9 o 0 1", table3d: "A1 a a a o x\nR9 o 0 1", ota: "A1 (a 0) a x" },
  ...{ potentiometer: "A1 a b 0 x\nR9 b 0 1", memristor: "A1 (a 0) x", sidiode: "A1 (a 0) x" },
  ...{ sine: "A1 a o x", triangle: "A1 a o x", square: "A1 a o x", oneshot: "A1 a null null o x" },
  ...{ aswitch: "A1 a (a 0) x", pswitch: "A1 (a 0) (a 0) x", zener: "A1 (a 0) x", core: "A1 (a 0) x" },
  ...{ lcouple: "A1 (a 0) (o 0) x\nR9 o 0 1", capacitoric: "A1 (a 0) x", capacitor: "A1 (a 0) x" },
  ...{ inductoric: "A1 (b 0) x\nR9 a b 1", inductor: "A1 (b 0) x\nR9 a b 1", cmeter: "A1 a o x", lmeter: "A1 a o x" },
};
const PSPICE = ".options dialect=pspice";
const digital = (device: string) => `${PSPICE}\n.model t ugate\n.model i uio\nU1 ${device}`;
const states = (values: string) =>
  ["0", "1", "x", "r", "f", "z"].map((name, at) => `s${at}name=${name} ${values.replaceAll("s-", `s${at}`)}`);
Object.assign(USERS, {
  ugate: digital("BUF p g $D_HI y x i"),
  utgate: digital("BUF3 p g $D_HI $D_HI y x i"),
  ueff: digital("DFF(1) p g $D_HI $D_HI $D_HI $D_HI q $D_NC x i"),
  ugff: digital("DLTCH(1) p g $D_HI $D_HI $D_HI $D_HI q $D_NC x i"),
  udly: digital("DLYLINE p g $D_HI y x i"),
  urom: digital("ROM(1,1) p g $D_HI $D_HI y x i DATA=B$01$"),
  uram: digital("RAM(1,1) p g $D_HI $D_LO $D_HI $D_HI y x i"),
  urwm: digital("RAM(1,1) p g $D_HI $D_LO $D_HI $D_HI y x i"),
  upld: digital("PLAND(1,1) p g $D_HI y x i DATA=B$1$"),
  uadc: digital("ADC(1) p g a a 0 $D_LO s o b x i"),
  udac: digital("DAC(1) p g b a 0 $D_HI x i"),
  ubtg: digital("NBTG p g $D_HI $D_HI y x i"),
  uio: digital("BUF p g $D_HI y t x"),
  gasfet: `${PSPICE}\nB1 a 0 0 x`,
  nigbt: `${PSPICE}\nZ1 a 0 0 x`,
  dinput: digital("BUF p g $D_HI y t i\nN1 a 0 b x dgtlnet=y i\nR9 b 0 1"),
  doutput: digital("BUF p g y z t i\nO1 a 0 x dgtlnet=y i"),
});
const VALUES: Record<string, string> = {
  ...{ level: "1", inertial_delay: "true", quasimod: "1", fraction: "false", num_coeff: "[1]", den_coeff: "[1 1]" },
  ...{ int_ic: "[0]", in_gain: "1", in_offset: "0", input_file: "x.txt", tnom: "27", tref: "27" },
  ...{ mode: "1", model: '"or"', log: "true", limit: "true", has_delay_cnt: "true" },
  ...{ pos_edge_trig: "true", retrig: "true", x: "[0 1]", y: "[0 1]" },
  ...{ table_values: '"01"', state_file: "states.txt", div_factor: "3", high_cycles: "1", i_count: "1" },
  ...{ reset_state: "0", select_value: "1", astate_no: "1", rinit: "3k", timescale: "2" },
  ...{ table: "[1 1 0]", span: "3", offset: "1", amploffset: "1", amplscale: "1", timerelative: "true" },
  ...{ amplstep: "true", r_i: "true", db: "true", rad: "true", noise_programmatic: "true" },
  ...{ pb: "0.8", ld: "1u", wd: "1u", xl: "1u", xw: "1u", tpg: "1", nlev: "2", qbm: "1", xcjc: "0.5", ic: "0", nsub: "1e15", version: "3.3" },
};

/** What a card must have before the simulator looks at the rest. */
const NEEDED: Record<string, string[]> = {
  dinput: states("s-rlo=1 s-rhi=1"),
  doutput: states("s-vlo=0 s-vhi=1"),
  limit: ["out_lower_limit=0", "out_upper_limit=1"],
  s_xfer: ["num_coeff=[1]", "den_coeff=[1 1]"],
  d_source: ["input_file=x.txt"],
  ...{ d_lut: ['table_values="0111"'], d_genlut: ['table_values="01"'], d_state: ["state_file=states.txt"] },
  ...{ pwlts: ["x_array=[0 1]", "y_array=[0 1]"], filesource: ["file=wave.txt"], xfer: ["table=[1 1 0]"] },
  ...{ table2d: ["file=grid.txt"], table3d: ["file=cube.txt"] },
  pwl: ["x_array=[0 1]", "y_array=[0 1]"],
  multi_input_pwl: ["x=[0 1]", "y=[0 1]"],
  zener: ["v_breakdown=5"],
  ltra: ["r=1", "c=1p", "len=1"],
  txl: ["r=1", "c=1p", "length=1"],
  cpl: ["r=1 0 1", "c=1p 0 1p", "length=1"],
  core: ["h_array=[0 1]", "b_array=[0 1]", "area=1", "length=1"],
  ...{ capacitoric: ["c=1"], capacitor: ["c=1"], inductoric: ["l=1"], inductor: ["l=1"] },
};
/** Parameters that count only together with others. */
type Together = [names: string[], needed: string[]];
const POWER_MOSFET: Together[] = [[["rq", "vq", "texp1", "vp"], ["rd=1", "rq=1", "vq=1", "tt=1n"]]];
const MOSFET: Together[] = [
  [["version"], ["level=8"]],
  [["ucrit", "uexp", "neff"], ["level=2"]],
  [["delta", "xj", "nfs", "vmax", "theta", "eta", "kappa", "xl", "xw", "delvto", "delvt0"], ["level=3"]],
];
const DIODE: Together[] = [[["tbv2", "tikf", "ibvl", "nbvl"], ["bv=9", "ikf=1", "ibvl=1u"]]];
const BIPOLAR: Together[] = [[["vo", "gamma", "qco", "quasimod", "vg", "cn", "d"], ["rco=1", "quasimod=1"]]];
/** Those of a VBIC transistor count at its level only, and some with its temperature node. */
const VBIC_HEAT = ["rth", "cth", "selft"];
const TOGETHER: Record<string, Together[]> = {
  gasfet: [
    [["b", "vdelta", "vmax"], ["level=2"]],
    [["q", "gamma", "delta", "dvt", "dvtt", "btrk", "ng", "nd"], ["level=5"]],
    [["alphatce", "gammatc", "vbitc", "cgstce", "cgdtce"], ["level=5"]],
  ],
  core: [[["in_low", "in_high", "hyst", "out_lower_limit", "out_upper_limit"], ["mode=2"]]],
  delay: [[["delmin", "delmax"], ["has_delay_cnt=true"]]],
  ...{ vdmos: POWER_MOSFET, vdmosn: POWER_MOSFET, vdmosp: POWER_MOSFET },
  ...{ nmos: MOSFET, pmos: MOSFET, d: DIODE, npn: BIPOLAR, pnp: BIPOLAR },
};
const PART = `\`include "disciplines.vams"
module part(p, n); inout p, n; electrical p, n; analog I(p, n) <+ V(p, n); endmodule
`;
const FILES = {
  "part.va": PART,
  ...{ "x.txt": "0 0s\n", "states.txt": "0 0s 0 -> 0\n 1 -> 0\n", "wave.txt": "0 0\n1 1\n" },
  ...{ "grid.txt": "2 2 0 1 0 1 1 2 3 4", "cube.txt": "2 2 2 0 1 0 1 0 1 1 2 3 4 5 6 7 8" },
};

describe("model parameters", () => {
  const cases = MODELS.flatMap(({ types, levels = [""], parameters }) => {
    const names = parameters.flatMap(({ name, aliases }) => [name, ...aliases]);
    return types.flatMap((type) => levels.map((level) => [type, level, names] as const));
  });
  test.each(cases)("%s %s", (type, level, names) => {
    const said = (parameter: string) => {
      const [name = ""] = parameter.split("=");
      const isHeated = level !== "" && VBIC_HEAT.includes(name);
      const user = isHeated ? "Q1 a a 0 0 t x" : (USERS[`${type} ${name}`] ?? USERS[type] ?? "A1 [i j] o x");
      const together = (level === "" ? TOGETHER[type] : [])?.find(([names]) => names.includes(name));
      const all = together?.[1] ?? NEEDED[type] ?? [];
      const own = level === "" ? [] : [`level=${level}`, ...(isHeated ? ["rth=1"] : [])];
      const needed = [...own, ...all].filter((text) => !text.startsWith(`${name}=`));
      return messages(...BIAS, user, `.model x ${type}(${[...needed, parameter].join(" ")})`);
    };
    expect(said("bogus=1")).toMatch(UNKNOWN);
    const value = (name: string) => (name === "level" && level) || VALUES[name] || "0.4";
    const wrong = names.filter((name) => UNKNOWN.test(said(`${name}=${value(name)}`)));
    expect(wrong).toEqual([]);
  });
});

test.each(ELEMENTS.filter(({ parameters }) => parameters.length > 0))(
  "parameters of $title",
  ({ letter, parameters }) => {
    const cards: Record<string, string> = {
      ...{ r: "R2 a 0 1", c: "C2 a 0 1", l: "L2 a b 1", i: "I2 a 0 1", e: "E2 b 0 a 0 1", g: "G2 b 0 a 0 1" },
      ...{ f: "F2 b 0 V1 1", b: "B2 b 0 v=1", d: "D2 a 0 x", q: "Q2 a a 0 x", j: "J2 a 0 0 x" },
      z: "Z2 a 0 0 x",
      m: "M2 a a 0 0 x",
      ...{ t: "T2 a 0 b 0 z0=50 td=1n", o: "O2 a 0 b 0 x", u: "U2 a b 0 x l=1" },
      ...{ y: "Y2 a 0 b 0 x", p: "P2 a b 0 c d 0 x" },
      n: ".hdl part.va\nN2 a 0 x",
    };
    const type = {
      ...{ d: "d", q: "npn", j: "njf", z: "nmf", m: "nmos", o: "ltra(r=1 c=1p len=1)", u: "urc" },
      n: "part",
      ...{ y: "txl(r=1 c=1p length=1)", p: "cpl(r=1 0 1 c=1p 0 1p length=1)" },
    }[letter];
    const model = type ? [`.model x ${type}`] : [];
    const said = (text: string) => messages(...BIAS, "R3 b 0 1", `${cards[letter]} ${text}`, ...model);
    expect(said("bogus=1")).toMatch(UNKNOWN);
    // These give the value itself, so the card above cannot take them too.
    const values = new Set(["value", "v", "i"]);
    const others = parameters.filter((name) => !values.has(name));
    expect(others.filter((name) => UNKNOWN.test(said(`${name}=1`)))).toEqual([]);
  },
);

test("statements", () => {
  const known = (name: string) => !/there is no statement|not supported/.test(messages(`.${name} x`, ".op"));
  expect(known("bogus")).toBe(false);
  // `.endl` alone ends nothing, and the simulator says just that.
  const names = COMMANDS.flatMap(({ name, aliases }) => [name, ...aliases]).filter((n) => n !== "endl");
  expect(names.filter((name) => !known(name))).toEqual([]);
  expect(ANALYSIS_NAMES).toHaveLength(14);
});

test("options", () => {
  const said = (text: string) => messages(...BIAS, `.options ${text}`);
  expect(said("bogus=1")).toMatch(UNKNOWN);
  expect(OPTIONS.filter(([name, initial]) => said(`${name}=${initial}`) !== "")).toEqual([]);
});

test("waveforms and words of sources", () => {
  const values: Record<string, string> = { trnoise: "(1 1u)", trrandom: "(1 1u)", sffm: "(0 1 1meg 2 1k)" };
  for (const [name] of WAVEFORMS) {
    const wave = `${name}${values[name] ?? "(0 1 1 2)"}`;
    expect([name, messages(`V1 a 0 ${wave}`, "R1 a 0 1", ".tran 1u 10u")]).toEqual([name, ""]);
  }
  for (const [name] of SOURCE_WORDS) {
    const port = ["z0", "pwr", "freq"].includes(name) ? "portnum 1 " : "";
    expect([name, messages(`V1 a 0 ${port}${name} 1`, "R1 a 0 1", ".op")]).toEqual([name, ""]);
  }
});

test("functions and constants", () => {
  const said = (text: string) => messages("V1 a 0 0.5", `B1 b 0 v={${text}}`, "R1 b 0 1", ".op");
  expect(said("bogus(1)")).not.toBe("");
  for (const [name, syntax] of FUNCTIONS) {
    const count = syntax.split(",").filter((part) => !part.includes("...")).length;
    // `acosh` starts at 1.
    const first = name === "acosh" ? "2+v(a)" : "v(a)";
    const values = [first, "0", "1", "2", "3"].slice(0, count).join(",");
    expect([name, said(`${name}(${values})`)]).toEqual([name, ""]);
  }
  for (const [name, syntax] of RANDOM_FUNCTIONS) {
    const values = ["1", "0.1", "3"].slice(0, syntax.split(",").length).join(",");
    expect([name, said(`${name}(${values})`)]).toEqual([name, ""]);
  }
  for (const [name] of CONSTANTS) expect([name, said(name)]).toEqual([name, ""]);
});
