/** `.model` cards and the op-amp, which the simulator does not have built in. */

import type { ComponentKind } from "../../contracts";
import { parseNumber } from "./values";

/** kT/q at 27 °C, the temperature of the models. */
const THERMAL_VOLTAGE = 0.025865;

type Read = (key: string) => string;

/** A diode law through a point: `v` across the junction while `i` flows. */
export function saturationCurrent(v: number, i: number, rs: number, n: number): string {
  return (i / Math.expm1((v - i * rs) / (n * THERMAL_VOLTAGE))).toExponential(3);
}

const LED_EMISSION = 2;

/** The other way around: the voltage of an LED with this saturation current while `i` flows. */
export const ledVoltage = (saturation: number, i: number, rs: number): number =>
  LED_EMISSION * THERMAL_VOLTAGE * Math.log1p(i / saturation) + i * rs;

function ledCard(read: Read): string {
  const [vf, current, rs] = [read("vf"), read("if"), read("rs")].map((text) => parseNumber(text));
  const known = vf && current && rs !== null && rs !== undefined;
  const is = known ? saturationCurrent(vf, current, rs, LED_EMISSION) : "1e-18";
  return `d(is=${is} n=${LED_EMISSION} rs=${read("rs")} cjo=${read("cjo")} tt=${read("tt")})`;
}

const list = (read: Read, keys: string[]): string =>
  keys.map((key) => `${key}=${read(key)}`).join(" ");

const DIODE_KEYS = ["rs", "cjo", "tt"];
const BIPOLAR_KEYS = ["is", "bf", "vaf", "cje", "cjc", "tf"];
const JFET_KEYS = ["vto", "beta", "lambda", "cgs", "cgd"];

const mosfet = (type: string) => (read: Read) =>
  `${type}(level=1 ${list(read, ["vto", "kp", "lambda"])} cgso=${read("cgo")} cgdo=${read("cgo")})`;

/** The text after the name of the model. */
export const CARDS: Partial<Record<ComponentKind, (read: Read) => string>> = {
  switch: (read) => `sw(${list(read, ["vt", "vh", "ron", "roff"])})`,
  diode: (read) => `d(${list(read, ["is", "n", ...DIODE_KEYS])})`,
  zener: (read) => `d(is=1f ${list(read, ["bv", "ibv", ...DIODE_KEYS])})`,
  led: ledCard,
  npn: (read) => `npn(${list(read, BIPOLAR_KEYS)})`,
  pnp: (read) => `pnp(${list(read, BIPOLAR_KEYS)})`,
  nmos: mosfet("nmos"),
  pmos: mosfet("pmos"),
  "nmos-body": mosfet("nmos"),
  "pmos-body": mosfet("pmos"),
  njf: (read) => `njf(${list(read, JFET_KEYS)})`,
  pjf: (read) => `pjf(${list(read, JFET_KEYS)})`,
};

/**
 * An op-amp as seen from outside. Its input stage turns the input voltage into
 * a current of at most `slew` times C1, which gives the slew rate. C1 gives the
 * bandwidth and R1 the gain at DC. C1 grows with the gain so that R1 stays below
 * 100 MΩ, where the leakage of the diodes does not count. Two sharp diodes keep the output within `vp`
 * and `vn`. It draws no supply current, and its output current has no limit
 * but `rout`.
 */
export const OPAMP = `* Op-amp: gain, bandwidth, slew rate and supply limits
.subckt opamp plus minus out gain=200k gbw=1meg slew=500k vp=15 vn=-15 rout=75
Rin plus minus 10meg
.param w=6.283185307179586*gbw
.param c=max(1n,gain/(w*100meg))
B1 0 x i={slew*c*tanh(w/slew*v(plus,minus))}
C1 x 0 {c}
R1 x 0 {gain/(w*c)}
Vp p 0 {vp}
Vn n 0 {vn}
D1 x p limit
D2 n x limit
.model limit d(is=1p n=0.1)
E1 y 0 x 0 1
Rout y out {rout}
.ends opamp`;
