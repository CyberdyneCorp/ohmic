/** Buttons for the changes that the text asks for: each one makes the change, runs it and takes it back. */

import type { SimulationResult } from "../contracts";
import { h } from "../dom";
import { type Circuit, UNLOADED } from "./circuit";
import { difference } from "./lesson/change";
import { messageText } from "../message";
import { loadTools, type Outcome } from "./runs";
import type { Screen } from "./screen";

/** Longer changes would not fit on a button. */
const LONGEST = 48;

/** Of a long line, the words that are not in the old one, such as `bf=100` in a model. */
function shortened(line: string, old: string): string {
  if (line.length <= LONGEST) return line;
  const words = old.split(/[\s()]+/);
  const news = line.split(/[\s()]+/).filter((word) => !words.includes(word));
  const short = news.join(" ");
  return short !== "" && short.length <= LONGEST ? short : `${line.slice(0, LONGEST - 1)}…`;
}

/** What the button says, and which part of it is code. `old` is the netlist before the change. */
export function labelOf(change: string, old = ""): [words: string, code: string] {
  const [, how = "", rest = ""] = /^(with|without|adding|in) (.+)$/.exec(change) ?? [];
  const [first = "", ...others] = rest.split(/ ; | and (?=with |without |adding |in )/);
  if (how === "in") return ["Change", first.split(":", 1)[0] ?? ""];
  const words = { with: "Try", without: "Try it without", adding: "Add" }[how] ?? "Try";
  const code = shortened(first, old);
  return [words, others.length > 0 ? `${code} …` : code];
}

export class Step {
  readonly element: HTMLElement;
  readonly #change: string;
  readonly #circuit: Circuit;
  readonly #button = h("button", { class: "button", type: "button" });
  readonly #news = h("p", { class: "circuit-note", role: "status" });
  readonly #panel = h("div", { class: "step-panel", hidden: true });
  #isOn = false;
  #screen: Screen | null = null;

  constructor(change: string, circuit: Circuit) {
    this.#change = change;
    this.#circuit = circuit;
    this.#button.addEventListener("click", () => (this.#isOn ? circuit.withdraw() : void this.#take()));
    this.element = h("div", { class: "step" }, h("div", { class: "step-bar" }, this.#button, this.#news), this.#panel);
    this.#label();
  }

  #label(): void {
    if (this.#isOn) return this.#button.replaceChildren("Undo");
    const [words, code] = labelOf(this.#change, this.#circuit.changed().text);
    this.#button.replaceChildren(h("span", {}, `${words} `), h("code", {}, code));
  }

  async #take(): Promise<void> {
    this.#circuit.apply(this.#change, { left: () => this.#left() });
    this.#isOn = true;
    this.#label();
    this.#panel.hidden = false;
    this.#panel.replaceChildren(...this.#lines());
    this.#news.textContent = "Simulating";
    const before = await this.#circuit.reference();
    if (!this.#isOn) return;
    const outcome = await this.#circuit.run("reader");
    if (this.#isOn) await this.#show(before, outcome);
  }

  /** Something else changed the netlist, or somebody pressed Undo. */
  #left(): void {
    this.#isOn = false;
    this.#label();
    this.#news.textContent = "";
    this.#panel.hidden = true;
    this.#panel.replaceChildren();
    this.#screen?.destroy();
    this.#screen = null;
  }

  /** The lines that the netlist and its files lost and got. */
  #lines(): HTMLElement[] {
    const [old, now] = [this.#circuit.changed(), this.#circuit.changed(this.#change)];
    const files = Object.keys(old.files).map((name) => [old.files[name] ?? "", now.files[name] ?? ""] as const);
    const changes = [[old.text, now.text] as const, ...files].map(([before, after]) => difference(before, after));
    const line = (tag: "del" | "ins", sign: string) => (text: string) => h(tag, {}, `${sign} ${text.trim()}\n`);
    const lines = changes.flatMap(({ gone, added }) => [...gone.map(line("del", "−")), ...added.map(line("ins", "+"))]);
    const link = h("a", { href: `#${this.#circuit.figure.id}` }, "To the netlist");
    return [h("pre", { class: "step-lines", tabindex: 0, "aria-label": "Changed lines" }, ...lines), h("p", { class: "circuit-note" }, link)];
  }

  async #show(before: SimulationResult | null, outcome: Outcome): Promise<void> {
    const { result } = outcome;
    if (!result) {
      this.#news.textContent = outcome.reason === "unloaded" ? UNLOADED : "Stopped";
      return;
    }
    const { Screen, numbers } = await loadTools();
    if (!this.#isOn) return;
    this.#news.textContent = newsOf(result);
    this.#screen ??= new Screen();
    this.#screen.show(result, before);
    const errors = messagesOf(result).map((text) => h("li", { class: "error" }, ...messageText(text)));
    const parts = [errors.length > 0 && h("ul", { class: "step-errors" }, ...errors), numbers(before, result), this.#screen.element];
    this.#panel.append(...parts.filter((part) => part instanceof HTMLElement));
  }
}

/** Errors of a finished simulation are what test benches in it found. */
const errorsOf = ({ diagnostics }: SimulationResult) => diagnostics.filter(({ severity }) => severity === "error").map(({ message }) => message);

function newsOf(result: SimulationResult): string {
  if (result.status === "done") return errorsOf(result).length > 0 ? "Finished, and a test has failed" : "Finished";
  if (result.status === "unloaded") return UNLOADED;
  return "The simulation ended with an error";
}

function messagesOf(result: SimulationResult): string[] {
  const { status, points, message } = result;
  const told = errorsOf(result);
  if (status === "done") return told;
  if (status === "unloaded") return [];
  const failed = points.flatMap(({ error, analyses }) => [error, ...analyses.map(({ error }) => error)]);
  return [...told, ...failed, message].filter((text) => typeof text === "string" && text !== "") as string[];
}
