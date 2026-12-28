/**
 * Every kind of component: its pins, its values and how they are checked. How
 * it looks is in `../view/symbols.ts`, and its statements are in `elements.ts`.
 *
 * Places are grid steps. Parts with two pins are four steps long.
 */

import type {
  ComponentCatalogue,
  ComponentDefinition,
  ComponentGroup,
  ComponentKind,
  ParameterDefinition,
  PinDefinition,
  Rotation,
} from "../../contracts";
import type { Box } from "./geometry";

export type Rule =
  | "positive"
  | "not-negative"
  | "number"
  | "percent"
  /** Times and values in turn. */
  | "points"
  /** Any waveform, as SPICE writes it. */
  | "waveform"
  /** The name of a model or element, or nothing. */
  | "model"
  /** Anything that the simulator reads. */
  | "text"
  /** The pins of a block: see `block.ts`. */
  | "pins"
  /** The name of a file with Verilog. */
  | "file"
  /** The text of a file. */
  | "source";

export interface Parameter extends ParameterDefinition {
  rule: Rule;
  /** May be left empty. */
  optional?: boolean;
  /** May be left empty while another parameter is not. */
  unless?: string;
  /** Used only while there is no own model. */
  ofCard?: boolean;
  /** Shown and used only while another parameter has this value. */
  when?: { key: string; is: string };
}

export interface Definition extends ComponentDefinition {
  parameters: Parameter[];
  /** What the symbol covers, before it is mirrored and turned. */
  body: Box;
  /** How it is first put into a drawing. */
  rotation: Rotation;
}

const parameter = (
  key: string,
  label: string,
  unit: string,
  initial: string,
  rule: Rule = "positive",
  more: Partial<Parameter> = {},
): Parameter => ({ key, label, unit, initial, rule, ...more });

const pin = (name: string, x: number, y: number): PinDefinition => ({ name, at: { x, y } });
const TWO = [pin("a", 0, 0), pin("b", 4, 0)];
const DIODE = [pin("anode", 0, 0), pin("cathode", 4, 0)];
const FLAT: Box = { left: 0, top: -0.8, right: 4, bottom: 0.8 };
const ROUND: Box = { left: 0, top: -1, right: 4, bottom: 1 };
const TRANSISTOR: Box = { left: 0, top: -2, right: 3.6, bottom: 2 };
const FOUR: Box = { left: 0, top: -2, right: 4, bottom: 2 };
const POINT: Box = { left: -0.4, top: -0.4, right: 0.4, bottom: 0.4 };

const WAVES = ["DC", "sine", "pulse", "pwl", "custom"];

const wave = (is: string) => ({ when: { key: "wave", is } });

function sourceParameters(unit: string, value: string): Parameter[] {
  return [
    parameter("wave", "Waveform", "", "DC", "number", { choices: WAVES }),
    parameter("value", "Value", unit, value, "number", wave("DC")),
    parameter("offset", "Offset", unit, "0", "number", wave("sine")),
    parameter("amplitude", "Amplitude", unit, "1", "number", wave("sine")),
    parameter("frequency", "Frequency", "Hz", "1k", "positive", wave("sine")),
    parameter("low", "First value", unit, "0", "number", wave("pulse")),
    parameter("high", "Second value", unit, "5", "number", wave("pulse")),
    parameter("delay", "Delay", "s", "0", "not-negative", wave("pulse")),
    parameter("rise", "Rise time", "s", "1u", "positive", wave("pulse")),
    parameter("fall", "Fall time", "s", "1u", "positive", wave("pulse")),
    parameter("width", "Width", "s", "500u", "positive", wave("pulse")),
    parameter("period", "Period", "s", "1m", "positive", wave("pulse")),
    parameter("points", "Times and values", "", "0 0 1m 5", "points", wave("pwl")),
    parameter("custom", "Waveform text", "", "exp(0 5 0 100u)", "waveform", wave("custom")),
    parameter("ac", "AC magnitude", unit, "", "not-negative", { optional: true }),
  ];
}

const more = parameter("more", "Other parameters", "", "", "text", { optional: true });
const model = parameter("model", "Own .model name", "", "", "model", { optional: true });

/** The values of a card that the editor writes, or the name of an own one, and what follows it. */
const modelled = (card: Parameter[]): Parameter[] => [
  ...card.map((one) => ({ ...one, ofCard: true })),
  model,
  more,
];

const diodeRest = [
  parameter("rs", "Series resistance", "Ω", "0.5", "not-negative"),
  parameter("cjo", "Capacitance at 0 V", "F", "4p", "not-negative"),
  parameter("tt", "Transit time", "s", "10n", "not-negative"),
];
const bipolar = modelled([
  parameter("bf", "Current gain", "", "200"),
  parameter("is", "Saturation current", "A", "10f"),
  parameter("vaf", "Early voltage", "V", "80"),
  parameter("cje", "Emitter capacitance", "F", "8p", "not-negative"),
  parameter("cjc", "Collector capacitance", "F", "4p", "not-negative"),
  parameter("tf", "Transit time", "s", "400p", "not-negative"),
]);
const mosfet = (threshold: string, kp: string) => [
  parameter("w", "Channel width", "m", "100u", "positive", { unless: "model" }),
  parameter("l", "Channel length", "m", "1u", "positive", { unless: "model" }),
  ...modelled([
  parameter("vto", "Threshold voltage", "V", threshold, "number"),
  parameter("kp", "Transconductance", "A/V²", kp),
  parameter("lambda", "Channel modulation", "1/V", "0.02", "not-negative"),
  parameter("cgo", "Gate overlap", "F/m", "300p", "not-negative"),
  ]),
];
const jfet = modelled([
  parameter("vto", "Pinch-off voltage", "V", "-2", "number"),
  parameter("beta", "Transconductance", "A/V²", "1m"),
  parameter("lambda", "Channel modulation", "1/V", "0.01", "not-negative"),
  parameter("cgs", "Gate-source capacitance", "F", "4p", "not-negative"),
  parameter("cgd", "Gate-drain capacitance", "F", "2p", "not-negative"),
]);

type Shape = Pick<Definition, "pins" | "parameters" | "body"> & { rotation?: Rotation };

const define = (
  kind: ComponentKind,
  group: ComponentGroup,
  title: string,
  prefix: string,
  shape: Shape,
): Definition => ({ kind, group, title, prefix, rotation: 0, ...shape });

const WIRING = [
  define("ground", "wiring", "Ground", "", {
    pins: [pin("ground", 0, 0)],
    parameters: [],
    body: { left: -0.8, top: 0, right: 0.8, bottom: 1.6 },
  }),
  define("label", "wiring", "Net label", "", {
    pins: [pin("net", 0, 0)],
    parameters: [],
    body: { left: 0, top: -0.8, right: 3, bottom: 0.8 },
  }),
  define("voltage-probe", "wiring", "Voltage probe", "", {
    pins: [pin("tip", 0, 0)],
    parameters: [],
    body: { left: 0, top: -2, right: 2, bottom: 0 },
  }),
  define("current-probe", "wiring", "Current probe", "", {
    pins: [pin("clamp", 0, 0)],
    parameters: [],
    body: POINT,
  }),
];

const PASSIVE = [
  define("resistor", "passive", "Resistor", "R", {
    pins: TWO,
    parameters: [
      parameter("value", "Resistance", "Ω", "1k", "not-negative", { unless: "more" }),
      more,
    ],
    body: FLAT,
  }),
  define("potentiometer", "passive", "Potentiometer", "RV", {
    pins: [pin("a", 0, 0), pin("wiper", 2, -2), pin("b", 4, 0)],
    parameters: [
      parameter("value", "Resistance", "Ω", "10k"),
      parameter("position", "Wiper, from first pin", "%", "50", "percent"),
    ],
    body: { left: 0, top: -2, right: 4, bottom: 0.8 },
  }),
  define("capacitor", "passive", "Capacitor", "C", {
    pins: TWO,
    parameters: [
      parameter("value", "Capacitance", "F", "100n", "positive", { unless: "more" }),
      parameter("ic", "Initial voltage", "V", "", "number", { optional: true }),
      more,
    ],
    body: FLAT,
  }),
  define("inductor", "passive", "Inductor", "L", {
    pins: TWO,
    parameters: [
      parameter("value", "Inductance", "H", "1m", "positive", { unless: "more" }),
      parameter("ic", "Initial current", "A", "", "number", { optional: true }),
      more,
    ],
    body: FLAT,
  }),
  define("transformer", "passive", "Coupled inductors", "K", {
    pins: [pin("p1", 0, 0), pin("p2", 0, 4), pin("s1", 4, 0), pin("s2", 4, 4)],
    parameters: [
      parameter("primary", "Primary", "H", "10m"),
      parameter("secondary", "Secondary", "H", "10m"),
      parameter("coupling", "Coupling, 0 to 1", "", "0.99"),
      parameter("first", "Name of the primary", "", "", "model", { optional: true }),
      parameter("second", "Name of the secondary", "", "", "model", { optional: true }),
    ],
    body: { left: 0, top: 0, right: 4, bottom: 4 },
  }),
  define("switch", "passive", "Switch", "S", {
    pins: [pin("a", 0, 0), pin("b", 4, 0), pin("on", 1, 2), pin("ref", 3, 2)],
    parameters: modelled([
      parameter("vt", "Threshold", "V", "2.5", "number"),
      parameter("vh", "Hysteresis", "V", "0.5", "not-negative"),
      parameter("ron", "Resistance when on", "Ω", "10m"),
      parameter("roff", "Resistance when off", "Ω", "10meg"),
    ]),
    body: { left: 0, top: -1, right: 4, bottom: 2 },
  }),
];

const SOURCES = [
  define("voltage-source", "sources", "Voltage source", "V", {
    pins: [pin("plus", 0, 0), pin("minus", 4, 0)],
    parameters: sourceParameters("V", "5"),
    body: ROUND,
    rotation: 90,
  }),
  define("current-source", "sources", "Current source", "I", {
    pins: [pin("from", 0, 0), pin("to", 4, 0)],
    parameters: sourceParameters("A", "1m"),
    body: ROUND,
    rotation: 90,
  }),
];

const SEMICONDUCTORS = [
  define("diode", "semiconductors", "Diode", "D", {
    pins: DIODE,
    parameters: modelled([
      parameter("is", "Saturation current", "A", "2.5n"),
      parameter("n", "Emission coefficient", "", "1.75"),
      ...diodeRest,
    ]),
    body: FLAT,
  }),
  define("zener", "semiconductors", "Zener diode", "D", {
    pins: DIODE,
    parameters: modelled([
      parameter("bv", "Zener voltage", "V", "5.1"),
      parameter("ibv", "At a current of", "A", "5m"),
      ...diodeRest,
    ]),
    body: FLAT,
  }),
  define("led", "semiconductors", "LED", "D", {
    pins: DIODE,
    parameters: modelled([
      parameter("vf", "Forward voltage", "V", "2"),
      parameter("if", "At a current of", "A", "20m"),
      ...diodeRest,
    ]),
    body: { left: 0, top: -1.8, right: 4, bottom: 0.8 },
  }),
  define("npn", "semiconductors", "NPN transistor", "Q", {
    pins: [pin("c", 3, -2), pin("b", 0, 0), pin("e", 3, 2)],
    parameters: bipolar,
    body: TRANSISTOR,
  }),
  define("pnp", "semiconductors", "PNP transistor", "Q", {
    pins: [pin("c", 3, 2), pin("b", 0, 0), pin("e", 3, -2)],
    parameters: bipolar,
    body: TRANSISTOR,
  }),
  define("nmos", "semiconductors", "N-channel MOSFET", "M", {
    pins: [pin("d", 3, -2), pin("g", 0, 0), pin("s", 3, 2)],
    parameters: mosfet("1", "100u"),
    body: TRANSISTOR,
  }),
  define("pmos", "semiconductors", "P-channel MOSFET", "M", {
    pins: [pin("d", 3, 2), pin("g", 0, 0), pin("s", 3, -2)],
    parameters: mosfet("-1", "40u"),
    body: TRANSISTOR,
  }),
  define("nmos-body", "semiconductors", "N-channel MOSFET with a body pin", "M", {
    pins: [pin("d", 3, -2), pin("g", 0, 0), pin("s", 3, 2), pin("b", 4, 0)],
    parameters: mosfet("1", "100u"),
    body: FOUR,
  }),
  define("pmos-body", "semiconductors", "P-channel MOSFET with a body pin", "M", {
    pins: [pin("d", 3, 2), pin("g", 0, 0), pin("s", 3, -2), pin("b", 4, 0)],
    parameters: mosfet("-1", "40u"),
    body: FOUR,
  }),
  define("njf", "semiconductors", "N-channel JFET", "J", {
    pins: [pin("d", 3, -2), pin("g", 0, 0), pin("s", 3, 2)],
    parameters: jfet,
    body: TRANSISTOR,
  }),
  define("pjf", "semiconductors", "P-channel JFET", "J", {
    pins: [pin("d", 3, 2), pin("g", 0, 0), pin("s", 3, -2)],
    parameters: jfet,
    body: TRANSISTOR,
  }),
];

const AMPLIFIERS = [
  define("opamp", "amplifiers", "Op-amp", "X", {
    pins: [pin("plus", 0, 2), pin("minus", 0, 0), pin("out", 5, 1)],
    parameters: [
      parameter("gain", "Open-loop gain", "V/V", "200k"),
      parameter("gbw", "Gain-bandwidth", "Hz", "1meg"),
      parameter("slew", "Slew rate", "V/s", "500k"),
      parameter("vp", "Positive limit", "V", "15", "number"),
      parameter("vn", "Negative limit", "V", "-15", "number"),
      parameter("rout", "Output resistance", "Ω", "75"),
    ],
    body: { left: 0, top: -1.2, right: 5, bottom: 3.2 },
  }),
];

const LEVELS = [
  parameter("vhigh", "Level of 1", "V", "5", "number"),
  parameter("vlow", "Level of 0", "V", "0", "number"),
];
const DELAY = parameter("delay", "Delay", "s", "10n", "not-negative");
const START = parameter("start", "Output at the start", "", "0", "number", { choices: ["0", "1"] });

const single = (kind: ComponentKind, title: string) =>
  define(kind, "logic", title, "N", {
    pins: [pin("a", 0, 0), pin("y", 4, 0)],
    parameters: [DELAY, ...LEVELS],
    body: { left: 0, top: -0.9, right: 4, bottom: 0.9 },
  });

const gate = (kind: ComponentKind, title: string) =>
  define(kind, "logic", title, "N", {
    pins: [pin("a", 0, 0), pin("b", 0, 2), pin("y", 5, 1)],
    parameters: [DELAY, ...LEVELS],
    body: { left: 0, top: -0.3, right: 5, bottom: 2.3 },
  });

/** A vector gets one pin, or a pin for each of its bits. */
export const [ONE_PIN, EACH_BIT] = ["one pin", "a pin for each bit"] as const;

const COUNTER = `// Counts the rising edges of its clock.
\`timescale 1ns / 1ps

module counter #(parameter bits = 4) (
    input clk,
    output reg [bits-1:0] q
);
    initial q = 0;
    always @(posedge clk) q <= #10 q + 1;
endmodule
`;

const LOGIC = [
  single("inverter", "Inverter"),
  single("buffer", "Buffer"),
  gate("and", "AND gate"),
  gate("nand", "NAND gate"),
  gate("or", "OR gate"),
  gate("nor", "NOR gate"),
  gate("xor", "XOR gate"),
  define("flipflop", "logic", "D flip-flop", "N", {
    pins: [pin("d", 0, 0), pin("clk", 0, 2), pin("q", 5, 0), pin("qn", 5, 2)],
    parameters: [DELAY, START, ...LEVELS],
    body: { left: 0, top: -1, right: 5, bottom: 3 },
  }),
  define("module", "logic", "Block with Verilog", "N", {
    // They are the ports of the module: see `logic.ts`.
    pins: [],
    parameters: [
      parameter("module", "Module", "", "counter", "model"),
      parameter("file", "File", "", "counter.v", "file"),
      parameter("source", "Source", "", COUNTER, "source"),
      parameter("vectors", "Vectors have", "", ONE_PIN, "text", { choices: [ONE_PIN, EACH_BIT] }),
      ...LEVELS,
      parameter("more", "Parameters, such as bits=8", "", "", "text", { optional: true }),
    ],
    body: { left: 0, top: -1, right: 6, bottom: 1 },
  }),
];

const BLOCKS = [
  define("block", "blocks", "Any other element", "E", {
    // Those of its first values. `block.ts` gives the real ones.
    pins: [],
    parameters: [
      parameter("statement", "Statement, with $1 for the first pin", "", "$3 $4 $1 $2 10", "text"),
      parameter("pins", "Pins: left | right | top | bottom", "", "in+ in- | out+ out-", "pins", {
        optional: true,
      }),
    ],
    body: { left: 0, top: -1, right: 6, bottom: 3 },
  }),
];

export const CATALOGUE = [
  ...WIRING,
  ...PASSIVE,
  ...SOURCES,
  ...SEMICONDUCTORS,
  ...AMPLIFIERS,
  ...LOGIC,
  ...BLOCKS,
] satisfies ComponentCatalogue;

const byKind = new Map(CATALOGUE.map((definition) => [definition.kind, definition]));

export const isKind = (kind: unknown): kind is ComponentKind => byKind.has(kind as ComponentKind);

export function definitionOf(kind: ComponentKind): Definition {
  const definition = byKind.get(kind);
  if (!definition) throw new Error(`no component of kind ${kind}`);
  return definition;
}

/** Parts that become elements; the others only name or watch nodes. */
export const isElement = (kind: ComponentKind): boolean => definitionOf(kind).prefix !== "";

export const initialValues = (kind: ComponentKind): Record<string, string> =>
  Object.fromEntries(definitionOf(kind).parameters.map(({ key, initial }) => [key, initial]));
