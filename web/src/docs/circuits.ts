/** Adds buttons to the netlists of a page. The simulator loads when one of them runs for the first time. */

import type { Circuit as Content, NetlistDocument } from "../contracts";
import { h } from "../dom";
import { simulatorAddress } from "../site/router";
import type { Bench } from "./bench";
import { Editable } from "./editable";

let loading: Promise<Bench> | null = null;

/** One simulator serves the whole page, so starting a circuit stops the one before. */
function loadBench(): Promise<Bench> {
  loading ??= import("./bench").then(({ Bench }) => new Bench());
  loading.catch(() => {
    loading = null;
  });
  return loading;
}

export function mountCircuits(page: Document): void {
  const sources = [...page.querySelectorAll<HTMLElement>("[data-file]")].map((figure) => new Source(figure));
  for (const figure of page.querySelectorAll<HTMLElement>("[data-circuit]")) {
    const names = figure.dataset["circuit"]?.split(" ") ?? [];
    const circuit = new Circuit(figure, sources.filter(({ name }) => names.includes(name)));
    for (const source of circuit.sources) source.readers.push(circuit);
  }
}

/** Ctrl+Enter in a field runs what belongs to it. */
function onRunKey(figure: HTMLElement, run: () => void): void {
  figure.addEventListener("keydown", (event) => {
    if (event.key !== "Enter" || !(event.ctrlKey || event.metaKey)) return;
    event.preventDefault();
    run();
  });
}

/** A file, such as a model in Verilog-A, that netlists of the page read. */
class Source {
  readonly name: string;
  readonly readers: Circuit[] = [];
  readonly #block: Editable;

  constructor(figure: HTMLElement) {
    this.name = figure.dataset["file"] ?? "";
    this.#block = new Editable(figure.querySelector("pre") as HTMLElement);
    const note = h("p", { class: "circuit-note" }, "Netlists on this page read this file.");
    figure.append(h("div", { class: "circuit-bar" }, this.#block.button, note));
    onRunKey(figure, () => this.readers[0]?.start());
  }

  get text(): string {
    return this.#block.text;
  }

  get isChanged(): boolean {
    return this.#block.isChanged;
  }
}

class Circuit {
  readonly sources: Source[];
  readonly #deck: Editable;
  readonly #link: HTMLAnchorElement;
  /** The address of the circuit as the page was written. */
  readonly #address: string;
  readonly #run = h("button", { class: "button button-run", type: "button" }, "Run");
  readonly #note = h("p", { class: "circuit-note", role: "status" });
  readonly #result = h("div", { class: "circuit-result", role: "group", "aria-label": "Result", hidden: true });
  #isRunning = false;

  constructor(figure: HTMLElement, sources: Source[]) {
    this.sources = sources;
    this.#deck = new Editable(figure.querySelector(".deck") as HTMLElement);
    this.#link = figure.querySelector("a") as HTMLAnchorElement;
    this.#address = this.#link.href;
    this.#link.before(this.#run, this.#deck.button);
    this.#link.after(this.#note);
    figure.append(this.#result);
    this.#run.addEventListener("click", () => void this.#runOrStop());
    this.#link.addEventListener("click", (event) => void this.#open(event));
    onRunKey(figure, () => this.start());
  }

  start(): void {
    if (!this.#isRunning) void this.#runOrStop();
  }

  get #netlist(): NetlistDocument {
    const files = Object.fromEntries(this.sources.map(({ name, text }) => [name, text]));
    return { text: this.#deck.text, files };
  }

  async #runOrStop(): Promise<void> {
    if (this.#isRunning) return (await loadBench()).stop();
    this.#setRunning(true);
    try {
      const bench = await loadBench();
      this.#result.hidden = false;
      await bench.run(this.#netlist, this.#result);
    } catch {
      this.#result.hidden = false;
      this.#result.replaceChildren(
        h("p", { class: "error", role: "status" }, "The simulator could not be loaded. Check the connection."),
      );
    } finally {
      this.#setRunning(false);
    }
  }

  #setRunning(isRunning: boolean): void {
    this.#isRunning = isRunning;
    this.#run.textContent = isRunning ? "Stop" : "Run";
    this.#run.classList.toggle("button-stop", isRunning);
    this.#run.classList.toggle("button-run", !isRunning);
  }

  /** The address holds the netlist as written, so a changed one needs its own. */
  async #open(event: MouseEvent): Promise<void> {
    this.#note.textContent = "";
    if (![this.#deck, ...this.sources].some(({ isChanged }) => isChanged)) {
      this.#link.href = this.#address;
      return;
    }
    event.preventDefault();
    try {
      await this.#openChanged();
    } catch {
      this.#note.textContent = "The netlist could not be handed to the simulator. Check the connection.";
    }
  }

  async #openChanged(): Promise<void> {
    const [{ HANDED_OVER, packCircuit }, { save }] = await Promise.all([
      import("../site/simulator/link"),
      import("../site/simulator/store"),
    ]);
    const { text, files } = this.#netlist;
    const circuit: Content = { kind: "netlist", netlist: { text: `${text}\n`, files } };
    const packed = await packCircuit(circuit);
    if (packed) return this.#follow({ circuit: packed });
    // Too long for an address. The simulator is on the same server, so it sees what the browser keeps for this page.
    if (save(HANDED_OVER, circuit)) return this.#follow({ [HANDED_OVER]: "" });
    this.#note.textContent =
      "This netlist is too long for a link, and the browser did not keep it for the simulator. " +
      "Copy it into the netlist editor there.";
  }

  #follow(options: Record<string, string>): void {
    location.href = import.meta.env.BASE_URL + simulatorAddress(options);
  }
}
