/** Fills the examples of the page: elements with `data-demo`, and places in them with `data-slot`. */

import type { NetlistDocument } from "../../contracts";
import { h } from "../../dom";
import { engineering } from "../../units";
import { showDeck } from "../controls/deck";
import { Knob } from "../controls/knob";
import { pushButtons } from "../controls/switch";
import { Tube } from "../controls/tube";
import { ANALYSES, stage } from "./analyses";
import { BUCKS } from "./buck";
import { CHECK_DECKS, CHECKS } from "./checks";
import { CHIP_FILES, type ChipDemo, type Comparison, OPAMPS, TIMERS } from "./chips";
import { CIRCUITS } from "./circuits";
import { CONVERTERS } from "./converter";
import { CURVES } from "./curves";
import { Live, type LiveOptions, whenNear } from "./live";
import { Loop } from "./loop";
import {
  CENTRE,
  inverterDeck,
  inverterPicture,
  LOAD,
  mixedDeck,
  mixedPicture,
  portsDeck,
  portsPicture,
  smithPicture,
  sweepDeck,
  sweepPicture,
} from "./more";
import { PLLS } from "./pll";
import type { SimulationQueue } from "./queue";
import { column, measured, table } from "./read";

export interface DemoContext {
  queue: SimulationQueue;
  /** Opens a netlist in the simulator. */
  open: (netlist: NetlistDocument) => void;
  /** Called when the page goes away. */
  onDestroy: (end: () => void) => void;
}

class Demo {
  readonly element: HTMLElement;
  readonly #context: DemoContext;

  constructor(element: HTMLElement, context: DemoContext) {
    this.element = element;
    this.#context = context;
  }

  slot(name: string): HTMLElement {
    const slot = this.element.querySelector<HTMLElement>(`[data-slot="${name}"]`);
    if (!slot) throw new Error(`${this.element.dataset["demo"]} has no slot ${name}`);
    return slot;
  }

  tube(label: string, slot = "tube"): Tube {
    const tube = new Tube(label);
    this.slot(slot).replaceChildren(tube.element);
    this.#context.onDestroy(() => tube.destroy());
    return tube;
  }

  /** Moving charges on a drawing, with a button below it. */
  loop(drawing: string): Loop {
    const loop = new Loop(this.element.querySelector(drawing)!);
    this.slot("charges").replaceChildren(loop.button);
    this.#context.onDestroy(() => loop.destroy());
    return loop;
  }

  /** `deck` gives the netlist that the link to the simulator opens. */
  live(show: LiveOptions["show"], deck: () => string, files: Readonly<Record<string, string>> = {}): Live {
    const live = new Live({ key: this.element.dataset["demo"] ?? "", queue: this.#context.queue, show, files });
    this.slot("status").replaceChildren(live.status);
    this.element.querySelector("[data-open]")?.addEventListener("click", () => {
      this.#context.open({ text: deck(), files: namedFiles(deck(), files) });
    });
    return live;
  }
}

/** The files that a netlist reads, and those that these read. */
function namedFiles(deck: string, files: Readonly<Record<string, string>>): Record<string, string> {
  const named: Record<string, string> = {};
  const read = [deck];
  for (const text of read) {
    for (const [name, content] of Object.entries(files)) {
      if (name in named || !text.includes(`"${name}"`)) continue;
      named[name] = content;
      read.push(content);
    }
  }
  return named;
}

function mountInstrument(demo: Demo): void {
  let circuit = CIRCUITS[0];
  if (!circuit) return;
  const tube = demo.tube("Voltages of the circuit on the panel over time");
  let knobs: Knob[] = [];
  const deck = () => circuit?.deck(knobs[0]?.value ?? 0, knobs[1]?.value ?? 0) ?? "";
  const loop = demo.loop('[data-circuit="ringing"]');
  const live = demo.live((result) => {
    if (circuit) tube.draw(circuit.picture(result));
    if (circuit?.id === "ringing") loop.show(result);
  }, deck);
  const label = () => {
    const drawing = demo.element.querySelector(`[data-circuit="${circuit?.id}"]`);
    knobs.forEach((knob, index) => {
      const text = drawing?.querySelector(`[data-value="${index}"]`);
      if (text) text.textContent = circuit?.knobs[index]?.format(knob.value) ?? "";
    });
  };
  const choose = (id: string) => {
    circuit = CIRCUITS.find((one) => one.id === id);
    const onChange = () => {
      label();
      void live.run(deck());
    };
    knobs = circuit?.knobs.map((options) => new Knob({ ...options, onChange })) ?? [];
    for (const knob of knobs) knob.disabled = !live.works;
    demo.slot("knobs").replaceChildren(...knobs.map(({ element }) => element));
    for (const drawing of demo.element.querySelectorAll("[data-circuit]")) {
      drawing.toggleAttribute("hidden", drawing.getAttribute("data-circuit") !== id);
    }
    label();
    void live.run(deck(), circuit?.id);
  };
  demo.slot("choice").replaceChildren(pushButtons("Circuit", CIRCUITS, choose));
  choose(circuit.id);
}

function mountAnalyses(demo: Demo): void {
  let analysis = ANALYSES[0];
  const tube = demo.tube("Result of the chosen analysis");
  const deck = () => stage(analysis?.statements ?? []);
  const live = demo.live((result) => {
    const shown = analysis?.show(result);
    if (!shown) return;
    if ("traces" in shown) tube.draw(shown);
    else tube.print(shown.caption, shown.readings);
  }, deck);
  const choose = (id: string) => {
    analysis = ANALYSES.find((one) => one.id === id);
    showDeck(demo.slot("deck"), deck(), (line) => analysis?.statements.includes(line.trimEnd()) ?? false);
    demo.slot("explanation").textContent = analysis?.explanation ?? "";
    void live.run(deck(), analysis && `analysis-${analysis.id}`);
  };
  demo.slot("choice").replaceChildren(pushButtons("Analysis", ANALYSES, choose));
  choose(ANALYSES[0]?.id ?? "");
}

function mountCurves(demo: Demo): void {
  let curve = CURVES[0];
  if (!curve) return;
  const tube = demo.tube("Curves of the chosen device");
  let knob: Knob | null = null;
  const deck = () => curve?.deck(knob?.value ?? 0) ?? "";
  const live = demo.live((result) => curve && tube.draw(curve.picture(result)), deck);
  const choose = (id: string) => {
    curve = CURVES.find((one) => one.id === id);
    if (!curve) return;
    knob = new Knob({ ...curve.knob, onChange: () => void live.run(deck()) });
    knob.disabled = !live.works;
    demo.slot("knobs").replaceChildren(knob.element);
    demo.slot("explanation").textContent = curve.model;
    void live.run(deck(), `curves-${curve.id}`);
  };
  demo.slot("choice").replaceChildren(pushButtons("Device", CURVES, choose));
  choose(curve.id);
}

function mountInverter(demo: Demo): void {
  const tube = demo.tube("Input and output of the inverter, with both delays marked");
  const rows: [name: string, unit: string][] = [["fall", "s"], ["rise", "s"], ["low", "V"], ["mean", "A"]];
  const statements = inverterDeck(LOAD).split("\n").filter((line) => line.startsWith(".meas"));
  const knob = new Knob({
    ...{ label: "Load", from: 5e-15, to: 150e-15, value: LOAD, log: true, channel: 2 },
    format: (value) => engineering(value, "F", 2),
    onChange: () => void live.run(inverterDeck(knob.value)),
  });
  const live: Live = demo.live((result) => {
    tube.draw(inverterPicture(result));
    const lines = rows.map(([name, unit], index) =>
      h("tr", {}, h("th", { scope: "row" }, statements[index] ?? ""), h("td", {}, engineering(measured(result, name), unit))),
    );
    demo.slot("readings").replaceChildren(...lines);
  }, () => inverterDeck(knob.value));
  knob.disabled = !live.works;
  demo.slot("knobs").replaceChildren(knob.element);
  void live.run(inverterDeck(LOAD), "inverter");
}

function mountSweep(demo: Demo): void {
  const tube = demo.tube("Response of the resonant circuit with five resistors");
  const live = demo.live((result) => tube.draw(sweepPicture(result)), () => sweepDeck);
  void live.run(sweepDeck, "sweep");
}

function mountMixed(demo: Demo): void {
  const tube = demo.tube("Capacitor voltage, drive, trigger and flip-flop over one microsecond");
  const live = demo.live((result) => tube.draw(mixedPicture(result)), () => mixedDeck);
  void live.run(mixedDeck, "mixed");
}

function mountPorts(demo: Demo): void {
  const smith = demo.tube("Smith chart of the reflection at the first port", "smith");
  const gain = demo.tube("Transmission and reflection over frequency");
  const knob = new Knob({
    ...{ label: "Capacitor", from: 20e-12, to: 200e-12, value: CENTRE, log: true, channel: 1 },
    format: (value) => engineering(value, "F", 2),
    onChange: () => void live.run(portsDeck(knob.value)),
  });
  const live: Live = demo.live((result) => {
    smith.draw(smithPicture(result));
    gain.draw(portsPicture(result));
    const reflection = Math.max(...column(table(result, "sp"), "s_1_1", "decibels").slice(0, 31));
    demo.slot("readings").textContent =
      `${measured(result, "corner").toFixed(2).replace("-", "−")} dB pass at 100 MHz. ` +
      `Below 32 MHz at most ${reflection.toFixed(0).replace("-", "−")} dB come back.`;
  }, () => portsDeck(knob.value));
  knob.disabled = !live.works;
  demo.slot("knobs").replaceChildren(knob.element);
  void live.run(portsDeck(CENTRE), "ports");
}

/** A row of the table: a formula, its value and what the simulation gives. */
function comparison({ what, formula, expected, found, format }: Comparison): HTMLElement {
  const name = h("th", { scope: "row" }, what, h("span", { class: "chip-formula" }, formula));
  // A curve that is cut or too small may not have what is measured.
  const measured = Number.isFinite(found) ? format(found) : "–";
  return h("tr", {}, name, h("td", {}, format(expected)), h("td", { class: "chip-found" }, measured));
}

/** A chip in one of its circuits, with knobs, and with formulas beside the results. */
function mountChip(demo: Demo, circuits: readonly ChipDemo[]): void {
  let circuit = circuits[0];
  if (!circuit) return;
  const tube = demo.tube(circuit.label);
  let knobs: Knob[] = [];
  const deck = () => circuit?.deck(knobs.map(({ value }) => value)) ?? "";
  /** The values in each netlist that is on its way, the newest last. */
  const asked = new Map<string, number[]>();
  const live = demo.live((result, netlist) => {
    const values = asked.get(netlist);
    if (!circuit || !values) return;
    // Nothing older comes any more. The same netlist may: first as a recording, then live.
    for (const older of asked.keys()) {
      if (older === netlist) break;
      asked.delete(older);
    }
    tube.draw(circuit.picture(result, values));
    demo.slot("readings").replaceChildren(...circuit.compare(result, values).map(comparison));
    demo.slot("remark").textContent = circuit.remark(values, result);
  }, deck, CHIP_FILES);
  const run = (recording?: ChipDemo["id"]) => {
    const netlist = deck();
    asked.delete(netlist);
    asked.set(netlist, knobs.map(({ value }) => value));
    void live.run(netlist, recording);
  };
  const release = () => {
    live.wait("Simulating");
    run();
  };
  const choose = (id: string) => {
    circuit = circuits.find((one) => one.id === id);
    if (!circuit) return;
    const before = circuit.sharesValues ? knobs.map(({ value }) => value) : [];
    asked.clear();
    live.forget();
    tube.describe(circuit.label);
    const turning = circuit.isSlow
      ? { onChange: () => live.wait("Let go of the knob to simulate"), onRelease: release }
      : { onChange: () => run() };
    knobs = circuit.knobs.map((options) => new Knob({ ...options, ...turning }));
    knobs.forEach((knob, index) => knob.set(before[index] ?? knob.value));
    for (const knob of knobs) knob.disabled = !live.works;
    demo.slot("knobs").replaceChildren(...knobs.map(({ element }) => element));
    if (circuit.isSlow) live.wait("Simulating");
    // A recording has the first values of the knobs.
    run(circuit.knobs.every(({ value }, index) => value === knobs[index]?.value) ? circuit.id : undefined);
  };
  if (circuits.length > 1) demo.slot("choice").replaceChildren(pushButtons("Circuit", circuits, choose));
  choose(circuit.id);
}

function mountChecks(demo: Demo): void {
  const cells = CHECKS.map(({ what, formula, expected, format }) => {
    const found = h("td", { class: "checks-found" }, "…");
    const texts = [h("td", {}, formula), h("td", {}, format(expected)), found];
    demo.slot("checks").append(h("tr", {}, h("th", { scope: "row" }, what), ...texts));
    return found;
  });
  let deck: keyof typeof CHECK_DECKS = "check-divider";
  const live = demo.live((result) => {
    CHECKS.forEach((check, index) => {
      const cell = cells[index];
      if (check.deck === deck && cell) cell.textContent = check.format(check.read(result));
    });
  }, () => CHECK_DECKS[deck]);
  const again = demo.slot("again") as HTMLButtonElement;
  const all = async () => {
    again.disabled = true;
    for (const name of Object.keys(CHECK_DECKS) as (keyof typeof CHECK_DECKS)[]) {
      deck = name;
      await live.run(CHECK_DECKS[name], name);
    }
    again.disabled = !live.works;
  };
  again.addEventListener("click", () => void all());
  void all();
}

const DEMOS: Record<string, (demo: Demo) => void> = {
  instrument: mountInstrument,
  analyses: mountAnalyses,
  curves: mountCurves,
  inverter: mountInverter,
  sweep: mountSweep,
  mixed: mountMixed,
  ports: mountPorts,
  timer: (demo) => mountChip(demo, TIMERS),
  opamp: (demo) => mountChip(demo, OPAMPS),
  converter: (demo) => mountChip(demo, CONVERTERS),
  pll: (demo) => mountChip(demo, PLLS),
  buck: (demo) => mountChip(demo, BUCKS),
  checks: mountChecks,
};

export function mountDemos(page: HTMLElement, context: DemoContext): void {
  for (const element of page.querySelectorAll<HTMLElement>("[data-demo]")) {
    const mount = DEMOS[element.dataset["demo"] ?? ""];
    const start = () => mount?.(new Demo(element, context));
    if (element.dataset["demo"] === "instrument") start();
    else context.onDestroy(whenNear(element, start));
  }
  for (const deck of page.querySelectorAll<HTMLElement>("[data-deck]")) {
    showDeck(deck, deck.textContent ?? "");
  }
}
