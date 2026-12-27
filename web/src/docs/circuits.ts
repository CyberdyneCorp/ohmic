/** Adds buttons to the netlists of a page. The simulator loads when one of them runs for the first time. */

import type { Circuit as Content } from "../contracts";
import { h } from "../dom";
import { simulatorAddress } from "../site/router";
import type { Bench } from "./bench";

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
  for (const figure of page.querySelectorAll<HTMLElement>("[data-circuit]")) new Circuit(figure);
}

class Circuit {
  readonly #figure: HTMLElement;
  readonly #deck: HTMLElement;
  readonly #link: HTMLAnchorElement;
  /** As the page was written. */
  readonly #original: { text: string; address: string };
  readonly #run = h("button", { class: "button button-run", type: "button" }, "Run");
  readonly #edit = h("button", { class: "button", type: "button" }, "Change");
  readonly #note = h("p", { class: "circuit-note", role: "status" });
  readonly #result = h("div", { class: "circuit-result", role: "group", "aria-label": "Result", hidden: true });
  #field: HTMLTextAreaElement | null = null;
  #isRunning = false;

  constructor(figure: HTMLElement) {
    this.#figure = figure;
    this.#deck = figure.querySelector(".deck") as HTMLElement;
    this.#link = figure.querySelector("a") as HTMLAnchorElement;
    this.#original = { text: this.#deck.textContent ?? "", address: this.#link.href };
    this.#link.before(this.#run, this.#edit);
    this.#link.after(this.#note);
    figure.append(this.#result);
    this.#run.addEventListener("click", () => void this.#runOrStop());
    this.#edit.addEventListener("click", () => this.#editOrRestore());
    this.#link.addEventListener("click", (event) => void this.#open(event));
    figure.addEventListener("keydown", (event) => {
      if (event.key !== "Enter" || !(event.ctrlKey || event.metaKey) || this.#isRunning) return;
      event.preventDefault();
      void this.#runOrStop();
    });
  }

  get #text(): string {
    return this.#field?.value ?? this.#original.text;
  }

  async #runOrStop(): Promise<void> {
    if (this.#isRunning) return (await loadBench()).stop();
    this.#setRunning(true);
    try {
      const bench = await loadBench();
      this.#result.hidden = false;
      await bench.run(this.#text, this.#result);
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

  /** Puts the netlist into a field, or the original one back. */
  #editOrRestore(): void {
    if (this.#field) {
      this.#field.replaceWith(this.#deck);
      this.#field = null;
      this.#edit.textContent = "Change";
      return;
    }
    const { text } = this.#original;
    const label = this.#figure.querySelector(".deck")?.getAttribute("aria-label") ?? "Netlist";
    this.#field = h("textarea", {
      ...{ class: "deck deck-field", "aria-label": label, rows: text.split("\n").length },
      ...{ spellcheck: "false", autocapitalize: "off", autocomplete: "off", wrap: "off" },
    });
    this.#field.value = text.replace(/\n$/, "");
    this.#deck.replaceWith(this.#field);
    this.#edit.textContent = "Undo changes";
    this.#field.focus();
  }

  /** The address holds the netlist as written, so a changed one needs its own. */
  async #open(event: MouseEvent): Promise<void> {
    this.#note.textContent = "";
    if (this.#text.trimEnd() === this.#original.text.trimEnd()) {
      this.#link.href = this.#original.address;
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
    const circuit: Content = { kind: "netlist", netlist: { text: `${this.#text}\n`, files: {} } };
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
