/** The timer 555 and the op-amp 741, with their models from `examples` and what their data sheets promise. */

import type { SimulationResult } from "../../contracts";
import { engineering } from "../../units";
import type { KnobOptions } from "../controls/knob";
import { spice } from "../controls/spice";
import type { Picture } from "../controls/tube";
import type { RecordingName } from "../records";
import { measured, table, trace } from "./read";

import opampModel from "../../../../examples/opamp741.va?raw";
import buckAverage from "../../../../examples/buck_averaged.va?raw";
import buckModel from "../../../../examples/buck_fast.vams?raw";
import converterModel from "../../../../examples/sar_adc_10b.vams?raw";
import converterBench from "../../../../examples/tb_sar_adc_10b.vams?raw";
import pllModel from "../../../../examples/pll_cp_intn.vams?raw";
import pllBench from "../../../../examples/tb_pll_cp_intn.vams?raw";
import timerModel from "../../../../examples/timer555.va?raw";

type Setting = Omit<KnobOptions, "onChange">;
type Values = readonly number[];

/** A formula beside what the simulation gives for the same quantity. */
export interface Comparison {
  what: string;
  formula: string;
  expected: number;
  found: number;
  format: (value: number) => string;
}

export interface ChipDemo {
  id: RecordingName;
  title: string;
  /** What the screen shows, for those who do not see it. */
  label: string;
  knobs: Setting[];
  deck: (values: Values) => string;
  picture: (result: SimulationResult, values: Values) => Picture;
  compare: (result: SimulationResult, values: Values) => Comparison[];
  /** What to notice with these values. */
  remark: (values: Values, result: SimulationResult) => string;
  /** Takes longer than a knob should wait, so it runs when the knob is let go. */
  isSlow?: boolean;
  /** All views have the same knobs, which stay where they are when another view is chosen. */
  sharesValues?: boolean;
}

export const CHIP_FILES: Readonly<Record<string, string>> = {
  "timer555.va": timerModel,
  "opamp741.va": opampModel,
  "sar_adc_10b.vams": converterModel,
  "tb_sar_adc_10b.vams": converterBench,
  "pll_cp_intn.vams": pllModel,
  "tb_pll_cp_intn.vams": pllBench,
  "buck_fast.vams": buckModel,
  "buck_averaged.va": buckAverage,
};

const unit = (name: string, digits: number) => (value: number) => engineering(value, name, digits);
const percent = (value: number) => `${(100 * value).toFixed(1)} %`;

/** A time for `.tran`, which must agree with the picture in more digits than a value of a part has. */
const seconds = (time: number) => time.toPrecision(6);

/** The next of 1, 2, 5, 10, 20 and so on, so that divisions of a screen have simple values. */
export function roundUp(value: number): number {
  const power = 10 ** Math.floor(Math.log10(value));
  const digit = [1, 2, 5, 10].find((digit) => digit * power >= value * (1 - 1e-9)) ?? 10;
  return Number((digit * power).toPrecision(3));
}

const MODEL_PINS = "*  gnd trig out rst cont thrs disch vcc";

/** Signals over the time since `start`, before which the simulation settles. */
function traces(result: SimulationResult, names: [name: string, channel: 1 | 2 | 3][], start = 0): Picture["traces"] {
  const set = table(result, "tran");
  return names.map(([name, channel]) => {
    const found = trace(set, name, channel);
    return { ...found, x: Float64Array.from(found.x, (time) => time - start) };
  });
}

/** The scale stays, so that one sees what the supply does. */
const TIMER_VOLTAGE = { from: -2, to: 18, unit: "V", format: (value: number) => `${value.toFixed(0)} V` };

const resistor = (label: string, channel: 1 | 2): Setting => ({
  ...{ label, from: 1e3, to: 100e3, value: 10e3, log: true, channel },
  format: unit("Ω", 2),
});
const capacitor = (channel: 2 | 3): Setting => ({
  ...{ label: "C", from: 10e-9, to: 1e-6, value: 100e-9, log: true, channel },
  format: unit("F", 2),
});
const supply: Setting = { label: "Supply", from: 4.5, to: 16, value: 9, channel: 4, format: unit("V", 2) };

function astableTimes([ra = 0, rb = 0, c = 0]: Values) {
  const period = Math.LN2 * (ra + 2 * rb) * c;
  // The first cycle begins at 0 V and is longer. The capacitor at `cont` also needs its time.
  return { period, start: 2 * period + 200e-6, width: roundUp(3 * period) };
}

const astable: ChipDemo = {
  id: "timer-astable",
  title: "Oscillator",
  label: "Capacitor and output of the oscillating timer over time",
  knobs: [resistor("RA", 1), resistor("RB", 2), capacitor(3), supply],
  deck(values) {
    const [ra = 0, rb = 0, c = 0, vcc = 0] = values;
    const { period, start, width } = astableTimes(values);
    const step = spice(width / 400);
    const middle = `v(out) val=${spice(vcc / 2)}`;
    return `A timer 555 as an oscillator
.hdl "timer555.va"
.model m555 timer555
Vcc   vcc   0     pwl(0 0 1u ${spice(vcc)})
Ra    vcc   disch ${spice(ra)}
Rb    disch cap   ${spice(rb)}
Ctime cap   0     ${spice(c)}
Ccont cont  0     10n
${MODEL_PINS}
N1 0   cap  out vcc cont cap  disch vcc m555
.tran ${step} ${seconds(start + period + width)} ${seconds(start)} ${step}
.meas tran period trig ${middle} rise=1 targ ${middle} rise=2
.meas tran on     when v(out)=${spice(vcc / 2)} rise=1
.meas tran off    when v(out)=${spice(vcc / 2)} fall=1
.meas tran duty   param='off > on ? (off-on)/period : 1+(off-on)/period'
.print tran v(cap) v(out)
.end
`;
  },
  picture(result, values) {
    const { width } = astableTimes(values);
    // The picture begins with an edge, so that it stands still while a knob turns.
    const shown = traces(result, [["v(cap)", 1], ["v(out)", 2]], measured(result, "on"));
    return { x: { from: 0, to: width, unit: "s" }, y: TIMER_VOLTAGE, traces: shown };
  },
  compare(result, values) {
    const [ra = 0, rb = 0] = values;
    return [
      {
        ...{ what: "Frequency", formula: "1 / (ln 2 · (RA + 2 RB) · C)", format: unit("Hz", 4) },
        ...{ expected: 1 / astableTimes(values).period, found: 1 / measured(result, "period") },
      },
      {
        ...{ what: "Duty cycle", formula: "(RA + RB) / (RA + 2 RB)", format: percent },
        ...{ expected: (ra + rb) / (ra + 2 * rb), found: measured(result, "duty") },
      },
    ];
  },
  remark: () =>
    "The supply is in neither formula: both thresholds are parts of it, so the curves grow and the frequency stays.",
};

const pulseWidth = ([r = 0, c = 0]: Values) => Math.log(3) * r * c;
const pulseWindow = (values: Values) => roundUp(1.4 * pulseWidth(values));

const oneShot: ChipDemo = {
  id: "timer-oneshot",
  title: "One pulse",
  label: "Trigger, capacitor and output of the timer over time",
  knobs: [resistor("R", 1), capacitor(2), supply],
  deck(values) {
    const [r = 0, c = 0, vcc = 0] = values;
    const width = pulseWindow(values);
    const step = spice(width / 400);
    const middle = `v(out) val=${spice(vcc / 2)}`;
    return `A timer 555 makes one pulse for each trigger
.hdl "timer555.va"
.model m555 timer555
Vcc   vcc  0   ${spice(vcc)}
Vtrig trig 0   pulse(${spice(vcc)} 0 ${spice(width / 10)} 100n 100n ${spice(width / 50)})
R1    vcc  cap ${spice(r)}
Ctime cap  0   ${spice(c)}
Ccont cont 0   10n
${MODEL_PINS}
N1 0   trig out vcc cont cap  cap   vcc m555
.tran ${step} ${seconds(width)} 0 ${step}
.meas tran width trig ${middle} rise=1 targ ${middle} fall=1
.print tran v(trig) v(cap) v(out)
.end
`;
  },
  picture(result, values) {
    const shown = traces(result, [["v(trig)", 3], ["v(cap)", 1], ["v(out)", 2]]);
    return { x: { from: 0, to: pulseWindow(values), unit: "s" }, y: TIMER_VOLTAGE, traces: shown };
  },
  compare: (result, values) => [
    {
      ...{ what: "Length of the pulse", formula: "ln 3 · R · C", format: unit("s", 4) },
      ...{ expected: pulseWidth(values), found: measured(result, "width") },
    },
  ],
  remark: () => "A short low level at the trigger starts the pulse. It ends when the capacitor has two thirds of the supply.",
};

export const TIMERS = [astable, oneShot];

/** The amplifier has 15 V on both sides, and its output ends 2 V before that. */
const HIGHEST = 13;
const FEEDBACK = 10e3;
const PERIODS = 2;

/** What each limit leaves of a sine at the output. */
export function limitsOf([gain = 1, sr = 0, gbw = 0, amplitude = 0, frequency = 0]: Values) {
  const wanted = gain * amplitude;
  const bandwidth = gbw / gain;
  const passed = wanted / Math.hypot(1, frequency / bandwidth);
  // A triangle that rises for half a period.
  const triangle = sr / (4 * frequency);
  const steepness = 2 * Math.PI * frequency * passed;
  return { wanted, bandwidth, passed, triangle, steepness, peak: Math.min(passed, triangle, HIGHEST) };
}

/**
 * Whole periods until nothing is left of the start: seven time constants. With `uic` the output starts at 0 V while
 * the input has its crest, which is where a triangle would be.
 */
function settling(values: Values): number {
  const [, , , , frequency = 1] = values;
  return Math.ceil((7 * frequency) / (2 * Math.PI * limitsOf(values).bandwidth)) + 1;
}

const perMicrosecond = (value: number) => `${(value / 1e6).toPrecision(3)} V/\u2060µs`;

function limitRemark(values: Values): string {
  const [, sr = 0, , , frequency = 0] = values;
  const { wanted, bandwidth, passed, triangle, steepness } = limitsOf(values);
  if (Math.min(passed, triangle) > HIGHEST) {
    return "The supply limits: the output ends 2 V before it, and the sine is cut.";
  }
  if (steepness > sr) {
    return `The slew rate limits: a sine would need ${perMicrosecond(steepness)}, and the output turns into a triangle.`;
  }
  if (passed < 0.9 * wanted) {
    return `The bandwidth limits: ${unit("Hz", 2)(frequency)} is too fast for ${unit("Hz", 2)(bandwidth)}. The sine is smaller and late, but stays a sine.`;
  }
  return "Nothing limits: the output is the sine that it should be.";
}

const opamp: ChipDemo = {
  id: "opamp-sine",
  title: "Amplifier",
  label: "The output of the op-amp and what it should be, over two periods",
  knobs: [
    { label: "Gain", from: 2, to: 50, value: 2, log: true, channel: 1, format: (value) => value.toPrecision(2) },
    { label: "Slew rate", from: 0.1e6, to: 20e6, value: 0.5e6, log: true, channel: 2, format: perMicrosecond },
    { label: "gbw", from: 0.2e6, to: 10e6, value: 1e6, log: true, channel: 3, format: unit("Hz", 2) },
    { label: "Input", from: 0.02, to: 5, value: 5, log: true, channel: 4, format: unit("V", 2) },
    { label: "Frequency", from: 1e3, to: 200e3, value: 20e3, log: true, channel: 5, format: unit("Hz", 2) },
  ],
  deck(values) {
    const [gain = 1, sr = 0, gbw = 0, amplitude = 0, frequency = 1] = values;
    const start = settling(values) / frequency;
    const step = spice(1 / (100 * frequency));
    return `An op-amp 741 amplifies a sine
.hdl "opamp741.va"
.model m741 opamp741 gbw=${spice(gbw)} sr=${spice(sr)}
Vcc vcc 0   15
Vee vee 0   -15
Vin in  0   0 sin(0 ${spice(amplitude)} ${spice(frequency)} 0 0 90) ac 1
Rf  out inm ${spice(FEEDBACK * (gain - 1))}
Rg  inm 0   ${spice(FEEDBACK)}
Rl  out 0   10k
N1  in inm out vcc vee m741
* What the output should be
E1  ideal 0 in 0 ${spice(gain)}
.tran ${step} ${seconds(start + PERIODS / frequency)} ${seconds(start)} ${step} uic
.ac dec 20 10 100meg
.meas tran swing  pp v(out)
.meas tran middle avg v(out)
.meas tran slope  deriv v(out) when v(out)=middle rise=1
.meas ac   low    find vm(out) at=10
.meas ac   corner when vm(out)='low/sqrt(2)' fall=1
.print tran v(ideal) v(out)
.print ac v(out)
.end
`;
  },
  picture(result, values) {
    const [, , , , frequency = 1] = values;
    const largest = roundUp(Math.min(limitsOf(values).wanted, 16));
    const y = { from: -1.6 * largest, to: 1.6 * largest, unit: "V" };
    const shown = traces(result, [["v(ideal)", 1], ["v(out)", 2]], settling(values) / frequency);
    return { x: { from: 0, to: PERIODS / frequency, unit: "s" }, y, traces: shown };
  },
  compare(result, values) {
    const [, sr = 0] = values;
    const { bandwidth, steepness, peak } = limitsOf(values);
    return [
      {
        ...{ what: "Bandwidth", formula: "gbw / gain", format: unit("Hz", 3) },
        ...{ expected: bandwidth, found: measured(result, "corner") },
      },
      {
        ...{ what: "Steepest slope, at most", formula: "2π · f · sine, or the slew rate", format: perMicrosecond },
        ...{ expected: Math.min(steepness, sr), found: measured(result, "slope") },
      },
      {
        ...{ what: "Peak, at most", formula: "bandwidth, slew rate / 4f, or supply", format: unit("V", 3) },
        ...{ expected: peak, found: measured(result, "swing") / 2 },
      },
    ];
  },
  remark: limitRemark,
};

export const OPAMPS = [opamp];
