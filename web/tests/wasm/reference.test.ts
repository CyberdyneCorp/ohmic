/** What the editor suggests and explains must exist in the simulator. */

import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { beforeAll, describe, expect, test } from "vitest";
import { ANALYSIS_NAMES, COMMANDS, OPTIONS } from "../../src/editor/reference/commands";
import { ELEMENTS, SOURCE_WORDS, WAVEFORMS } from "../../src/editor/reference/elements";
import { CONSTANTS, FUNCTIONS, RANDOM_FUNCTIONS } from "../../src/editor/reference/functions";
import { MODELS } from "../../src/editor/reference/models";
import { type LanguageReference, SYSTEM_VERILOG } from "../../src/editor/reference/systemverilog";
import { VERILOG_A } from "../../src/editor/reference/veriloga";
import { loadWasm, root, simulate } from "./load";

beforeAll(async () => {
  await loadWasm();
});

/** Everything that the simulator says about a netlist. */
const messages = (...lines: string[]): string => messagesWith(FILES, ...lines);

function messagesWith(files: Record<string, string>, ...lines: string[]): string {
  const result = simulate(["t", ...lines, ""].join("\n"), { files });
  const errors = result.points.flatMap(({ error, analyses }) => [error, ...analyses.map((a) => a.error)]);
  return [...result.diagnostics.map(({ message }) => message), ...errors].filter(Boolean).join("\n");
}

const UNKNOWN =
  /unknown parameter|no parameter|has no effect|not supported|there is no statement|no option|not a function|unknown function|no function|does not affect/;

const BIAS = ["V1 a 0 1", "R1 a 0 1", ".op"];
const LINE = "A1 %hd(a 0) %hd(o 0) %vd(a 0) %vd(o 0) x\nR9 o 0 1";
const PAIR = "A1 %hd(a 0) %hd(o 0) %hd(p 0) %hd(q 0) %vd(a 0) %vd(o 0) %vd(p 0) %vd(q 0) x\nR7 o 0 1\nR8 p 0 1\nR9 q 0 1";
/** An element for each type of model, or for one parameter of it, so that the simulator reads the card. */
const USERS: Record<string, string> = {
  ...{ d: "D1 a 0 x", npn: "Q1 a a 0 x", pnp: "Q1 a a 0 x", njf: "J1 a 0 0 x", pjf: "J1 a 0 0 x" },
  ...{ nmf: "Z1 a 0 0 x", pmf: "Z1 a 0 0 x", nhfet: "Z1 a 0 0 x", phfet: "Z1 a 0 0 x" },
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
  ...{ spice2poly: "A1 [%vd a 0] %vd(o 0) x", bidi_bridge: "A1 [a] [i] null x", seegen: "A1 null null [a] x" },
  ...{ tline: LINE, mlin: LINE, cpline: PAIR, cpmlin: PAIR, msopen: "A1 %gd(a 0) x" },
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
  ["0", "1", "x", "r", "f", "z"].flatMap((name, at) => [`s${at}name=${name}`, ...values.replaceAll("s-", `s${at}`).split(" ")]);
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
  ...{ q: "2", agd: "1e-6", wb: "9e-5", nb: "1e14", mun: "1000", "urc k": "2", den_domain: "1e-12" },
  ...{ cntl_array: "[0 1]", freq_array: "[1 2]", dc_array: "[0.1 0.9]", pw_array: "[1u 2u]", x_array: "[0 1]", y_array: "[0 1]" },
};
Object.assign(VALUES, {
  ...{ direction: "1", strength: "1", "spice2poly coef": "[0 1]", perlim: "false", scaling: "[1]", scdelay: "[1n]" },
  ...{ "seegen trise": "1p", "seegen tfall": "1n", "seegen tperiod": "20n" },
  ...{ "mlin model": "2", "cpmlin model": "1", "msopen model": "3", msopen_model: "1", disp: "4", tranmodel: "1", er: "4", ere: "2", ero: "2" },
});
for (const type of ["nmf", "pmf", "nhfet", "phfet"]) Object.assign(VALUES, { [`${type} m`]: "2", [`${type} mc`]: "2" });
for (const name of ["mt1", "mt2", "mv1"]) VALUES[name] = "2";
Object.assign(VALUES, { gatemod: "1", flcomp: "2.3", ...{ "nhfet level": "5", "phfet level": "5" } });
for (const name of ["flnqs", "flcono", "flsh", "tunode"]) VALUES[name] = "1";
Object.assign(VALUES, { cfbe: "-1", ajei: "2", aljei: "2", ajep: "2", aljep: "2" });
for (const name of ["r", "l", "g", "c", "rs"]) VALUES[`cpl ${name}`] = "1 0 1";
for (const name of ["atod", "dtoa"]) for (const at of [1, 2, 3, 4]) VALUES[`${name}${at}`] = "part";
["0", "1", "x", "r", "f", "z"].forEach((state, at) => (VALUES[`s${at}name`] = state));
Object.assign(VALUES, {
  ...{ "txl gd": "1e-15", "cpl gd": "1e-15 0 1e-15", narrow: "1n", short: "1n" },
  ...{ digpower: "part", sxname: "x", "d_lut table_values": '"0111"', signals: '"d[1]"', "memristor rmax": "20k" },
  ...{ "summer in_gain": "[1 1]", "summer in_offset": "[0 0]", "mult in_gain": "[1 1]", "mult in_offset": "[0 0]" },
  ...{ h_array: "[0 1]", b_array: "[0 1]", file: '"wave.txt"', "xfer file": '"response.txt"' },
  ...{ "table2d file": '"grid.txt"', "table3d file": '"cube.txt"' },
});

/** What a card must have before the simulator looks at the rest. */
const NEEDED: Record<string, string[]> = {
  dinput: states("s-rlo=1 s-rhi=1"),
  doutput: states("s-vlo=0 s-vhi=1"),
  limit: ["out_lower_limit=0", "out_upper_limit=1"],
  s_xfer: ["num_coeff=[1]", "den_coeff=[1 1]"],
  d_source: ["input_file=x.txt"],
  ...{ d_lut: ['table_values="0111"'], d_genlut: ['table_values="01"'], d_state: ["state_file=states.txt"] },
  ...{ spice2poly: ["coef=[0 1]"], seegen: ["tperiod=10n"] },
  ...{ pwlts: ["x_array=[0 1]", "y_array=[0 1]"], filesource: ["file=wave.txt"], xfer: ["table=[1 1 0]"] },
  ...{ table2d: ["file=grid.txt"], table3d: ["file=cube.txt"] },
  pwl: ["x_array=[0 1]", "y_array=[0 1]"],
  multi_input_pwl: ["x=[0 1]", "y=[0 1]"],
  zener: ["v_breakdown=5"],
  ltra: ["r=1", "c=1p", "len=1"],
  txl: ["r=1", "l=1n", "c=1p", "length=1"],
  cpl: ["r=1 0 1", "l=1n 0 1n", "c=1p 0 1p", "length=1"],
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
const LIMITS: Together[] = [[["out_lower_limit", "out_upper_limit"], ["out_lower_limit=0", "out_upper_limit=1"]]];
const HFET: Together[] = [[["a1", "a2", "mv1", "phib", "talpha", "mt1", "mt2", "ck1", "ck2", "cm1", "cm2", "cm3", "astar"], ["gatemod=1"]]];
const SIZE: Together[] = [[["narrow", "short"], ["cj=1"]]];
/** Those of a VBIC transistor count at its level only, and some with its temperature node. */
const VBIC_HEAT = ["rth", "cth", "selft"];
const TOGETHER: Record<string, Together[]> = {
  gasfet: [
    [["b", "vdelta", "vmax"], ["level=2"]],
    [["q", "gamma", "delta", "dvt", "dvtt", "btrk", "ng", "nd"], ["level=5"]],
    [["alphatce", "gammatc", "vbitc", "cgstce", "cgdtce"], ["level=5"]],
  ],
  core: [[["in_low", "in_high", "hyst", "out_lower_limit", "out_upper_limit"], ["mode=2"]]],
  xfer: [[["file"], []]],
  d_source: [[["signals"], ["input_file=bits.vcd"]]],
  seegen: [[["scaling", "scdelay"], ["scaling=[1]", "scdelay=[1n]"]]],
  ...{ int: LIMITS, d_dt: LIMITS, c: SIZE, cap: SIZE },
  delay: [[["delmin", "delmax"], ["has_delay_cnt=true"]]],
  ...{ vdmos: POWER_MOSFET, vdmosn: POWER_MOSFET, vdmosp: POWER_MOSFET },
  ...{ nhfet: HFET, phfet: HFET },
  ...{ nmos: MOSFET, pmos: MOSFET, d: DIODE, npn: BIPOLAR, pnp: BIPOLAR },
};
const PART = `\`include "disciplines.vams"
module part(p, n); inout p, n; electrical p, n; analog I(p, n) <+ V(p, n); endmodule
`;
const DUMP = "$timescale 1 ns $end\n$var wire 2 ! d $end\n$enddefinitions $end\n#0\nb0 !\n#5\nb10 !\n";
const CHIP = `[IBIS Ver] 4.2
[File Name] chip.ibs
[Component] Chip
[Manufacturer] Nobody
[Package]
R_pkg 0.1 NA NA
L_pkg 1n NA NA
C_pkg 1p NA NA
[Pin] signal model
1 OUT OUT
2 OUTN OUT
[Diff Pin] inv_pin vdiff tdelay_typ
1 2 NA 0
[Model] OUT
Model_type Output
C_comp 1p NA NA
[Voltage Range] 3 NA NA
[Pulldown]
-3 -60m NA NA
0 0 NA NA
6 120m NA NA
[Pullup]
-3 60m NA NA
0 0 NA NA
6 -120m NA NA
[Ramp]
dV/dt_r 1.2/1n NA NA
dV/dt_f 1.2/1n NA NA
[End]
`;

const FILES = {
  "chip.ibs": CHIP,
  "bits.vcd": DUMP,
  "part.va": PART,
  "both.vams": `\`include "disciplines.vams"
module both(a, y); input a; output y; electrical a; reg y; initial y = 0; analog I(a) <+ V(a); endmodule
`,
  "gate.v": "module gate(input a, output y); assign y = ~a; endmodule\n",
  "real.v": "module half(input wreal a, output wreal y); assign y = a / 2; endmodule\n",
  ...{ "x.txt": "0 0s\n", "states.txt": "0 0s 0 -> 0\n 1 -> 0\n", "wave.txt": "0 0\n1 1\n", "response.txt": "1 1 0\n" },
  ...{ "rom.hex": ":0100000001FE\n:00000001FF\n", "grid.txt": "2 2 0 1 0 1 1 2 3 4", "cube.txt": "2 2 2 0 1 0 1 0 1 1 2 3 4 5 6 7 8" },
};

/** Complete cards for each entry of a model that is made of cards. */
const CARDS: Record<string, string> = {
  options: "options defa=1p",
  "x.mesh": "x.mesh loc=2 n=21",
  domain: "domain num=1 material=1",
  material: "material num=1 silicon",
  doping: "doping unif n.type conc=1e16",
  models: "models srh",
  mobility: "mobility material=1 mumax=1000",
  method: "method itlim=30",
};

const BASE = [
  "options base.depth=0.5 base.area=0.1 base.length=1",
  "doping unif p.type conc=1e17 x.l=0 x.h=0.7",
  "doping unif n.type conc=1e19 x.l=0 x.h=0.3",
];

/** What only two dimensions have. */
const PLANE: Record<string, string> = {
  "y.mesh": "y.mesh loc=1 n=5",
  electrode: "electrode num=1 ix.l=1 ix.h=1 iy.h=1",
  contact: "contact num=1 workf=4.1",
  interface: "interface domain=1 neighbor=2 sn=1 sp=1",
  boundary: "boundary domain=1 sn=1 sp=1",
};

const cardNames = (type: string) =>
  MODELS.find(({ types }) => types.includes(type))?.parameters.map(({ name }) => name) ?? [];
const deviceMessages = (element: string, model: string, cards: readonly string[]) =>
  messages(...BIAS, element, `.model x ${model}`, ...cards.map((card) => `+ ${card}`));

test.each([
  ["numd", "D1 a 0 x", []],
  ["nbjt", "Q1 a a 0 x", BASE],
] as const)("cards of a device from its doping: %s", (type, element, base) => {
  expect(cardNames(type)).toEqual(["level", ...Object.keys(CARDS), ...Object.keys(PLANE)]);
  const said = (...more: string[]) =>
    deviceMessages(element, `${type} level=1`, ["x.mesh loc=0 n=1", ...Object.values(CARDS), ...base, ...more]);
  expect(said()).toBe("");
  expect(said("bogus num=1")).toContain("there is no card `bogus`");
  for (const card of Object.values(PLANE)) expect(said(card)).toContain("needs two dimensions");
});

test.each([
  ["numd level=2", "D1 a 0 x w=2", 2],
  ["nbjt level=2", "Q1 a a 0 x w=2", 3],
  ["numos", "M1 a a 0 0 x w=2", 4],
] as const)("cards of a device in two dimensions: %s", (model, element, contacts) => {
  if (model === "numos") {
    expect(cardNames(model)).toEqual([...Object.keys(CARDS), ...Object.keys(PLANE)]);
  }
  const others = Array.from({ length: contacts - 1 }, (_, index) => index + 2);
  const electrodes = others.map((number) => `electrode num=${number} ix.l=${number} ix.h=${number} iy.h=1`);
  const own = { ...CARDS, options: "options defw=10u" };
  // The gate and the interface of these cards need an insulator.
  const corner = ["domain num=2 material=2 ix.h=2 iy.h=2", "material num=2 oxide"];
  const said = (...more: string[]) =>
    deviceMessages(element, model, [
      "x.mesh loc=0 n=1",
      "y.mesh loc=0 n=1",
      ...Object.values(own),
      ...Object.values(PLANE),
      ...corner,
      ...electrodes,
      ...more,
    ]);
  expect(said()).toBe("");
  expect(said("models surfmob transmob matchmob", "interface domain=1 neighbor=2 layer.width=0")).toBe("");
  expect(said("bogus num=1")).toContain("there is no card `bogus`");
});

describe("model parameters", () => {
  const cases = MODELS.filter(({ types }) => !types.some((type) => ["numd", "nbjt", "numos"].includes(type))).flatMap(({ types, levels = [""], parameters }) => {
    // Some that PSpice checks have no effect, and the reference says so.
    const checked = parameters.filter(({ summary }) => !summary.includes("not checked"));
    const names = checked.flatMap(({ name, aliases }) => [name, ...aliases]);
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
    const value = (name: string) => (name === "level" && level) || VALUES[`${type} ${name}`] || VALUES[name] || "0.4";
    // Some elements say something without any parameter, such as that nothing drives a port.
    const usual = said("");
    const wrong = names.flatMap((name) => {
      const message = said(`${name}=${value(name)}`);
      return message === "" || message === usual ? [] : [`${name}: ${message}`];
    });
    expect(wrong).toEqual([]);
  });
});

/** Ways to write each element, so that every parameter of its own fits one of them, which stands in place of `$`. */
const PINS = `${PSPICE}\n.model t ugate\n.model i uio\n.model o urom`;
const BUFFER = `${PINS}\nU1 BUF p g $D_HI y t i`;
const FORMS: Record<string, string[]> = {
  Resistor: ["R2 a 0 1 $", "R2 a 0 $"],
  Capacitor: ["C2 a 0 1 $", "C2 a 0 $"],
  Inductor: ["L2 a b 1 $", "L2 a b $", "L2 a b 1 x $\n.model x l"],
  "Coupled inductors": ["L2 a b 1\nL3 c 0 1\nR4 c 0 1\nK2 L2 L3 0.5 $"],
  "Voltage source": ["V2 b 0 1 $"],
  "Current source": ["I2 b 0 1 $"],
  "Voltage-controlled voltage source": ["E2 b 0 a 0 1 $", "E2 b 0 a 0 $", "E2 b 0 $"],
  "Voltage-controlled current source": ["G2 b 0 a 0 1 $", "G2 b 0 a 0 $", "G2 b 0 $"],
  "Current-controlled current source": ["F2 b 0 V1 1 $", "F2 b 0 V1 $"],
  "Current-controlled voltage source": ["H2 b 0 V1 1 $", "H2 b 0 V1 $"],
  "Expression source, pin of an IBIS file, or GaAs transistor of PSpice": [
    ...["B2 b 0 v=1 $", "B2 b 0 i=1 $", "B2 b 0 $", `${PSPICE}\nB2 a 0 0 x $\n.model x gasfet`],
    ...["file=chip.ibs pin=1", "file=chip.ibs", "pin=1"].map((chip) => `B2 vdd 0 b a ${chip} $`),
    "B2 vdd 0 b c a file=chip.ibs $",
  ],
  "Voltage-controlled switch": ["S2 a b a 0 x $\n.model x sw"],
  "Current-controlled switch": ["W2 a b V1 x $\n.model x csw"],
  Diode: ["D2 a 0 x $\n.model x d", ...["w=1u l=1u", "w=1u", "l=1u"].map((size) => `D2 a 0 x ${size} $\n.model x d(level=3)`)],
  "Bipolar transistor": ["Q2 a a 0 x $\n.model x npn", "Q2 a a 0 x $\n.model x npn(level=4)", "Q2 a a 0 x $\n.model x npn(level=8)"],
  JFET: ["J2 a 0 0 x $\n.model x njf", "J2 a 0 0 x $\n.model x njf(level=2)"],
  "MESFET or HFET, or IGBT of PSpice and LTspice": [
    ...["nmf", "nmf(level=2)", "nhfet"].map((type) => `Z2 a 0 0 x $\n.model x ${type}`),
    `${PSPICE}\nZ2 a 0 0 x $\n.model x nigbt`,
  ],
  MOSFET: [
    ...["", "(level=8)", "(level=14)", "(level=58)", "(level=4 tox=0.02)", "(level=68 codfm=1 corg=1 rshg=1 corbnet=1)", "(level=73 codfm=1 corg=1 rshg=1 corbnet=1 xldld=0.1u)"].map((level) => `M2 a a 0 0 x $\n.model x nmos${level}`),
    "M2 a a 0 x $\n.model x vdmos",
  ],
  "Lossless transmission line": ["T2 a 0 b 0 z0=50 $", "T2 a 0 b 0 td=1n $", "T2 a 0 b 0 z0=50 f=1g $"],
  "Lossy transmission line, or digital output of PSpice": [
    "O2 a 0 b 0 x $\n.model x ltra(r=1 c=1p len=1)",
    `${PINS}\nO2 a 0 x $\n.model x doutput(${states("s-vlo=0 s-vhi=1").join(" ")})`,
  ],
  "Lossy transmission line, simple form": ["Y2 a 0 b 0 x $\n.model x txl(r=1 c=1p length=1)"],
  "Coupled transmission lines": ["P2 a b 0 c d 0 x $\n.model x cpl(r=1 0 1 c=1p 0 1p length=1)"],
  "Digital input of PSpice": [
    ...["$", "dgtlnet=y i $"].map((end) => `${BUFFER}\nN2 a 0 b x ${end}\n.model x dinput(${states("s-rlo=1 s-rhi=1").join(" ")})`),
  ],
  "RC line in sections, or digital device of PSpice": [
    ...["U2 a b 0 x $\n.model x urc", "U2 a b 0 x l=1 $\n.model x urc", `${BUFFER} $`],
    ...["1) p g $D_HI $D_HI z", "8) p g $D_HI $D_HI z7 z6 z5 z4 z3 z2 z1 z0"].map((pins) => `${PINS}\nU2 ROM(1,${pins} o i $`),
  ],
  "Verilog-A model or Verilog module": [".hdl part.va\nN2 a 0 x $\n.model x part", ".hdl gate.v\nN2 a c gate $\nR4 c 0 1k", ".hdl both.vams\nN2 a c both $\nR4 c 0 1k", ".hdl real.v\nN2 a c half $"],
};
const ELEMENT_VALUES: Record<string, string> = {
  ...{ value: "{v(a)}", vol: "{v(a)}", cur: "{v(a)}", v: "{v(a)}", i: "{v(a)}", q: "{v(a)}", flux: "{i(L2)}" },
  ...{ dgtlnet: "y i", data: "B$01$", file: "rom.hex", is: "0", agd: "1e-6", wb: "9e-5", nsubcdfm: "1e17" },
  ...{ "b file": "chip.ibs", "b model": "OUT", "b component": "Chip", "b pair": "1", "b typ": "typ", "b power": "on", "b drive": "off", "b buffer": "Output", xv_pu: "up", xv_pd: "down" },
};
/** Accepted, but not offered, by the letter of the element: other names for the value, for `noisy` and `dtemp`,
 * `tc=1,2` for both coefficients, and the words of `SOURCE_WORDS`. */
const OTHER_NAMES: Record<string, string> = {
  ...{ r: "r resistance noise tc", c: "c cap capacitance tc", l: "l inductance tc", e: "vol", g: "cur" },
  ...{ v: "ac portnum", i: "ac", n: "dt" },
};
/** Every short text in quotes in the simulator, which has all names that an element may read. */
function namesInSource(): string[] {
  const crates = ["circuit", "device", "models", "bsim", "hisim", "event"].map((name) => join(root, `crates/ohmic-${name}/src`));
  const files = crates.flatMap((crate) =>
    readdirSync(crate, { recursive: true }).map((name) => join(crate, String(name))).filter((name) => name.endsWith(".rs")),
  );
  const names = files.flatMap((file) => [...readFileSync(file, "utf8").matchAll(/"([a-z][a-z\d_]*)"/g)]);
  return [...new Set(names.map(([, name = ""]) => name))];
}

describe("parameters of elements", () => {
  const candidates = namesInSource();
  const cases = ELEMENTS.filter(({ letter }) => letter !== "x" && letter !== "a");
  test.each(cases)("$title", ({ letter, title, parameters }) => {
    const accepted = (name: string) =>
      FORMS[title]!.some((form) => {
        const card = form.replace(/ \$(?!D_)/, () => ` ${name}=${ELEMENT_VALUES[`${letter} ${name}`] ?? ELEMENT_VALUES[name] ?? "1"}`);
        return messages(...BIAS, "R3 b 0 1", card) === "";
      });
    expect(accepted("bogus")).toBe(false);
    const known = new Set([...parameters, ...(OTHER_NAMES[letter] ?? "").split(" ")]);
    const unknown = candidates.filter((name) => !known.has(name));
    expect(parameters.filter((name) => !accepted(name))).toEqual([]);
    expect(unknown.filter(accepted)).toEqual([]);
  });
});

test("statements", () => {
  const known = (name: string) => !/there is no statement|not supported/.test(messages(`.${name} x`, ".op"));
  expect(known("bogus")).toBe(false);
  // `.endl` alone ends nothing, and the simulator says just that.
  const names = COMMANDS.flatMap(({ name, aliases }) => [name, ...aliases]).filter((n) => n !== "endl");
  expect(names.filter((name) => !known(name))).toEqual([]);
  expect(ANALYSIS_NAMES).toHaveLength(17);
});

test("options", () => {
  // The error of a reduction means nothing without its frequency.
  const more = (text: string) => (text.startsWith("rcerror") ? " rcfreq=1g" : "");
  const said = (text: string) => messages(...BIAS, `.options ${text}${more(text)}`);
  expect(said("bogus=1")).toMatch(UNKNOWN);
  expect(OPTIONS.filter(([name, initial]) => said(`${name}=${initial}`) !== "")).toEqual([]);
});

const NO_PROGRAM = "`v1`: the source is `external`, but no program has set its value, so it keeps its DC value";

test("waveforms and words of sources", () => {
  const values: Record<string, string> = { trnoise: "(1 1u)", trrandom: "(1 1u)", external: "", sffm: "(0 1 1meg 2 1k)", vmrf: "(freq=1meg rate=100k)" };
  for (const [name] of WAVEFORMS) {
    const wave = `${name}${values[name] ?? "(0 1 1 2)"}`;
    expect([name, messages(`V1 a 0 ${wave}`, "R1 a 0 1", ".tran 1u 10u")]).toEqual([name, name === "external" ? NO_PROGRAM : ""]);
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

/** A file with what completion inserts, at a place where it belongs. */
function systemFile({ words: [word], level, template }: LanguageReference): string {
  const text = template.replace(/\$\{([^{}]*)\}/g, "$1");
  // Three kinds have a place of their own: what waits, what looks back at a clock, and what gives a text.
  const place = /^fork/.test(text) ? "process" : /^\$(past|rose|fell|stable|changed|sampled)/.test(text) ? "clock" : /^\$sformatf/.test(text) ? "text" : level;
  const inside = (here: string) => (place === here && word !== "modport" ? text : "");
  return `package shared; endpackage
${inside("file")}
interface bus; logic valid; logic [7:0] data; ${word === "modport" ? text : ""} endinterface
module part(input logic a, clk, enable, d, output logic y, q);
int count = 0, array [4]; logic [7:0] sum = 0;
logic ready = 1, valid, request = 0, grant = 0; string line;
${inside("module")}
function automatic int f(input int value);
int n = 0, y = 0;
while (n < 3) begin n++; ${inside("statement")} end
return y;
endfunction
initial count = f(0);
localparam int n = 9; logic [7:0] value = 1;
initial begin ${inside("process")} end
${place === "expression" ? `initial sum = ${text};` : ""}
${place === "clock" ? `assert property (@(posedge clk) ${text} == 1);` : ""}
${place === "text" ? `initial line = ${text};` : ""}
endmodule
`;
}

test("words of SystemVerilog", () => {
  const said = (text: string) => messagesWith({ "part.sv": text }, ".hdl part.sv", ...BIAS, "N2 a a a a y q part", "R2 y 0 1k", "R3 q 0 1k");
  expect(said("module part(input logic a); bogus endmodule")).not.toBe("");
  for (const one of SYSTEM_VERILOG) {
    for (const word of one.words.filter((word) => !/^(end.*|packed)$/.test(word))) {
      const template = one.template.replace(one.words[0] ?? "", () => word);
      expect([word, said(systemFile({ ...one, template }))]).toEqual([word, ""]);
    }
  }
});

test("random functions of Verilog-A", () => {
  const module = (value: string) => `\`include "disciplines.vams"
module part(a);
inout a; electrical a;
integer seed; real x;
analog begin
  @(initial_step) begin seed = 1; x = ${value}; end
  I(a) <+ x;
end
endmodule`;
  const said = (value: string, file: string) => messagesWith({ [file]: module(value) }, `.hdl ${file}`, ...BIAS, ".model m part", "N1 a m");
  for (const file of ["part.va", "part.vams"]) {
    expect(said("$rdist_nothing(seed, 1)", file)).toContain("$rdist_nothing");
    for (const { words, template } of VERILOG_A) {
      const value = template.replace(/\$\{([^{}]*)\}/g, "$1");
      for (const word of words) expect([word, said(value.replace(words[0] ?? "", () => word), file)]).toEqual([word, ""]);
    }
  }
});
