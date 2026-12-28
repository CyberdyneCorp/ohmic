/** The symbols, as paths. Ten units are one grid step, with the first pin at 0,0. */

import type { ComponentKind } from "../../contracts";

/** Units of a drawing for one grid step. */
export const UNIT = 10;

export interface SymbolShape {
  lines: string;
  /** Areas in the colour of the lines. */
  filled?: string;
  /** Areas in the colour of the paper, below the lines. */
  body?: string;
}

/** An arrow head with its tip at `x`,`y`, pointing along `dx`,`dy` (of length 1). */
function arrow(x: number, y: number, dx: number, dy: number, size = 6): string {
  const [baseX, baseY] = [x - dx * size, y - dy * size];
  const [sideX, sideY] = [-dy * size * 0.45, dx * size * 0.45];
  const corners = [
    [x, y],
    [baseX + sideX, baseY + sideY],
    [baseX - sideX, baseY - sideY],
  ];
  return `M${corners.map((corner) => corner.map((one) => one.toFixed(2)).join(" ")).join("L")}Z`;
}

const circle = (x: number, y: number, r: number): string =>
  `M${x - r} ${y}a${r} ${r} 0 1 0 ${2 * r} 0a${r} ${r} 0 1 0 ${-2 * r} 0Z`;

const ZIGZAG = "M0 0H10L11.7 -5L15 5L18.3 -5L21.7 5L25 -5L28.3 5L30 0H40";
const ROUND = `${circle(20, 0, 10)}M0 0H10M30 0H40`;
const DIODE = { lines: "M0 0H14M26 0H40M26 -6V6M14 -6L26 0L14 6Z", filled: "M14 -6L26 0L14 6Z" };

/** The cosine and sine of the slanted leads of a bipolar transistor. */
const [LEAD_X, LEAD_Y] = [0.872, 0.49];
const BIPOLAR = `M0 0H13M13 -9V9M13 -4L30 -13.5V-20M13 4L30 13.5V20${circle(20, 0, 15)}`;
const BIPOLAR_BODY = circle(20, 0, 15);

const MOSFET = "M0 0H10M10 -8V8M15 -11V-5M15 -3V3M15 5V11M15 -8H30V-20M15 8H30V20";
const JFET = "M0 0H14M14 -10V10M14 -6H30V-20M14 6H30V20";

const COILS = [0, 1, 2, 3].map(() => "a3 3 0 0 1 6 0").join("");
const primary = `M0 0H9V8${"a3 3 0 0 1 0 6".repeat(4)}V40H0`;
const secondary = `M40 0H31V8${"a3 3 0 0 0 0 6".repeat(4)}V40H40`;

const AND = "M10 -3V23H23A13 13 0 0 0 23 -3Z";
const OR = "M10 -3Q17 10 10 23H17Q30 22 36 10Q30 -2 17 -3Z";
const NOT = "M10 -8.5V8.5L27 0Z";
const INPUTS = "M0 0H10M0 20H10";
const FROM_CURVE = "M0 0H11.4M0 20H11.4";
const LATCH = "M10 -9V29H40V-9Z";
/** The letters of the pins, as wide as those of a block. */
const LETTERS = "M13.5 -3.5V3.5H16A3.5 3.5 0 0 0 16 -3.5ZM31 0A3 3.5 0 1 0 37 0A3 3.5 0 1 0 31 0M34.5 1.5L37.5 4.5";

const SYMBOLS: Record<ComponentKind, SymbolShape> = {
  ground: { lines: "M0 0V7M-8 7H8M-5 11H5M-2 15H2" },
  // The flag grows with its text: see `parts.ts`.
  label: { lines: "" },
  "voltage-probe": {
    lines: "M0 0L5 -5",
    filled: "M3.2 -5.4L5.4 -3.2L9 -5.2L19 -15.2A2.7 2.7 0 0 0 15.2 -19L5.2 -9Z",
  },
  "current-probe": { lines: `${circle(0, 0, 5)}M3.6 -3.6L8 -8`, filled: circle(10.5, -10.5, 3.4) },
  resistor: { lines: ZIGZAG },
  potentiometer: { lines: `${ZIGZAG}M20 -20V-12`, filled: arrow(20, -5.5, 0, 1, 7) },
  capacitor: { lines: "M0 0H17.5M17.5 -8V8M22.5 -8V8M22.5 0H40" },
  inductor: { lines: `M0 0H8${COILS}H40` },
  transformer: {
    lines: `${primary}${secondary}M18 8V32M22 8V32`,
    filled: `${circle(5, 8, 1.6)}${circle(35, 8, 1.6)}`,
  },
  switch: {
    lines: `M0 0H8.5M31.5 0H40M11.2 -1.2L28.5 -9${circle(10, 0, 1.5)}${circle(30, 0, 1.5)}M10 20V13H15M30 20V13H25M15 9H25V17H15ZM20 9V-4M4.5 17H8.5M6.5 15V19`,
  },
  "voltage-source": {
    lines: `${ROUND}M13 0H18M15.5 -2.5V2.5M24.5 -2.5V2.5`,
    body: circle(20, 0, 10),
  },
  "current-source": {
    lines: `${ROUND}M13 0H21`,
    filled: arrow(27, 0, 1, 0, 7),
    body: circle(20, 0, 10),
  },
  diode: DIODE,
  zener: { ...DIODE, lines: "M0 0H14M26 0H40M22.5 -8.5L26 -6V6L29.5 8.5M14 -6L26 0L14 6Z" },
  led: {
    lines: `${DIODE.lines}M18 -8L21 -13M24 -8L27 -13`,
    filled: `${DIODE.filled}${arrow(23.4, -17, 0.514, -0.857, 5)}${arrow(29.4, -17, 0.514, -0.857, 5)}`,
  },
  npn: { lines: BIPOLAR, filled: arrow(27.5, 12.1, LEAD_X, LEAD_Y), body: BIPOLAR_BODY },
  // The emitter is at the top.
  pnp: { lines: BIPOLAR, filled: arrow(16, -5.7, -LEAD_X, LEAD_Y), body: BIPOLAR_BODY },
  nmos: { lines: `${MOSFET}M15 0H30V8`, filled: arrow(15.5, 0, -1, 0, 7) },
  pmos: { lines: `${MOSFET}M15 0H30V-8`, filled: arrow(27, 0, 1, 0, 7) },
  "nmos-body": { lines: `${MOSFET}M15 0H40`, filled: arrow(15.5, 0, -1, 0, 7) },
  "pmos-body": { lines: `${MOSFET}M15 0H40`, filled: arrow(27, 0, 1, 0, 7) },
  njf: { lines: JFET, filled: arrow(13, 0, 1, 0, 7) },
  pjf: { lines: JFET, filled: arrow(4, 0, -1, 0, 7) },
  // Its size depends on its pins: see `block.ts`.
  block: { lines: "" },
  opamp: {
    lines: "M0 0H10M0 20H10M42 10H50M10 -12V32L42 10ZM13 0H18M13 20H18M15.5 17.5V22.5",
    body: "M10 -12V32L42 10Z",
  },
  inverter: { lines: `M0 0H10M32 0H40${NOT}${circle(29.5, 0, 2.5)}`, body: NOT },
  buffer: { lines: `M0 0H10M27 0H40${NOT}`, body: NOT },
  and: { lines: `${INPUTS}M36 10H50${AND}`, body: AND },
  nand: { lines: `${INPUTS}M41 10H50${AND}${circle(38.5, 10, 2.5)}`, body: AND },
  or: { lines: `${FROM_CURVE}M36 10H50${OR}`, body: OR },
  nor: { lines: `${FROM_CURVE}M41 10H50${OR}${circle(38.5, 10, 2.5)}`, body: OR },
  xor: { lines: `M0 0H7.4M0 20H7.4M36 10H50M6 -3Q13 10 6 23${OR}`, body: OR },
  flipflop: {
    lines: `${INPUTS}M40 0H50M45 20H50M10 16L16 20L10 24${LATCH}${LETTERS}${circle(42.5, 20, 2.5)}`,
    body: LATCH,
  },
  // Only for the bin. In a drawing, `block.ts` draws it with the ports of its module.
  module: { lines: "M8 -10H36V20H8ZM0 -3H8M0 5H8M0 13H8M36 5H44M16 -2L22 12L28 -2" },
};

export const symbolOf = (kind: ComponentKind): SymbolShape => SYMBOLS[kind];
