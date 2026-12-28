/** Questions of the text whose answer is a number: the reader writes one, and the simulation says whether it fits. */

import type { SimulationResult } from "../contracts";
import { h } from "../dom";
import { writeNumber } from "../schematic/model/numbers";
import { engineering } from "../units";
import { type Circuit, UNLOADED } from "./circuit";
import { type Ask, constantIn, fits, hintFor, readAnswer, readAsk, type Search, searchIn } from "./lesson/ask";
import { splitQuery } from "./lesson/change";
import { evaluate } from "./lesson/evaluate";
import type { Queue } from "./runs";

let count = 0;

/** Four digits, and a percentage without a prefix. */
const written = (value: number, unit: string): string =>
  unit === "%" ? `${Number(value.toPrecision(4))} %` : engineering(value, unit);

interface Verdict {
  isRight: boolean;
  text: string;
}

export class Question {
  readonly element: HTMLElement;
  readonly #ask: Ask;
  readonly #circuit: Circuit;
  readonly #queue: Queue;
  readonly #field: HTMLInputElement;
  readonly #verdict = h("p", { class: "ask-verdict", role: "status" });
  /** Only the last answer gets a verdict. */
  #turn = 0;

  constructor(text: string, circuit: Circuit, queue: Queue) {
    this.#ask = readAsk(text);
    this.#circuit = circuit;
    this.#queue = queue;
    const { label, unit, tolerance } = this.#ask;
    const id = `ask-${++count}`;
    this.#field = h("input", {
      ...{ class: "field ask-field", id, type: "text", "aria-describedby": `${id}-rule ${id}-verdict` },
      ...{ autocomplete: "off", autocapitalize: "off", spellcheck: "false", maxlength: 40 },
    });
    this.#verdict.id = `${id}-verdict`;
    const rule = h("p", { class: "circuit-note", id: `${id}-rule` }, `Right within ${tolerance} %.`);
    const line = h(
      "div",
      { class: "ask-line" },
      h("label", { for: id }, `${label}${unit && ` in ${unit}`}`),
      this.#field,
      h("button", { class: "button", type: "submit" }, "Check"),
      rule,
    );
    const form = h("form", { class: "ask", novalidate: true, "aria-label": "Your answer" }, line, this.#verdict);
    form.addEventListener("submit", (event) => {
      event.preventDefault();
      void this.#check();
    });
    this.#field.addEventListener("input", () => this.#say(null, ""));
    this.element = form;
  }

  #say(isRight: boolean | null, text: string): void {
    this.#verdict.textContent = text;
    this.#verdict.dataset["state"] = isRight === null ? "" : isRight ? "right" : "wrong";
  }

  async #check(): Promise<void> {
    const turn = ++this.#turn;
    const answer = readAnswer(this.#field.value, this.#ask.unit);
    this.#field.setAttribute("aria-invalid", String(typeof answer !== "number"));
    if (typeof answer !== "number") return this.#say(false, answer.mistake);
    this.#say(null, "Simulating");
    const verdict = await this.#judge(answer).catch((): Verdict => ({ isRight: false, text: "The simulation gave no number to compare." }));
    if (turn === this.#turn) this.#say(verdict.isRight, verdict.text);
  }

  async #judge(answer: number): Promise<Verdict> {
    const { about, unit, tolerance } = this.#ask;
    const search = searchIn(about);
    if (search) return this.#judgeSearch(search, answer);
    const constant = constantIn(about);
    if (constant !== null) return verdictOn(answer, constant, this.#ask, `It is ${written(constant, unit)}.`);
    const { query, change } = splitQuery(about);
    const result = await this.#simulate(change);
    if (!result) return { isRight: false, text: UNLOADED.replace("Run", "Check") };
    const value = evaluate(result, query);
    return verdictOn(answer, value, { unit, tolerance }, `The simulation gives ${written(value, unit)}.`);
  }

  async #judgeSearch({ query, goal, goalUnit, change }: Search, answer: number): Promise<Verdict> {
    const result = await this.#simulate(change(writeNumber(answer)));
    if (!result) return { isRight: false, text: UNLOADED.replace("Run", "Check") };
    const value = evaluate(result, query);
    const found = `With ${written(answer, this.#ask.unit)} the simulation gives ${written(value, goalUnit)}`;
    if (fits(value, goal, this.#ask.tolerance)) return { isRight: true, text: `Right. ${found}.` };
    return { isRight: false, text: `Not yet. ${found}, and not ${written(goal, goalUnit)}.` };
  }

  /** `null` if the simulator could not be loaded. */
  async #simulate(change: string): Promise<SimulationResult | null> {
    if (change === "") return this.#circuit.reference();
    const { result } = await this.#queue.add({ netlist: this.#circuit.changed(change), by: "reader" }).ended;
    return result?.status === "unloaded" ? null : result;
  }
}

function verdictOn(answer: number, expected: number, { unit, tolerance }: Pick<Ask, "unit" | "tolerance">, right: string): Verdict {
  if (fits(answer, expected, tolerance)) return { isRight: true, text: `Right. ${right}` };
  return { isRight: false, text: `${written(answer, unit)} does not fit. ${hintFor(answer, expected, tolerance)}` };
}
