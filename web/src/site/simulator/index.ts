/** The simulator as a view of its own: a tool bar, and the workbench in panes. */

import type { BenchStatus, Circuit, SiteOptions, WorkbenchHandle } from "../../contracts";
import { h } from "../../dom";
import { ExampleDialog } from "../../examples/dialog";
import { simulatorAddress } from "../router";
import { askToReplace } from "./ask";
import { createKeys } from "./keys";
import { checkCircuit, decodeCircuit, HANDED_OVER, isSmall, LINK_TIME, packCircuit } from "./link";
import { createMenu } from "./menu";
import { Panes } from "./panes";
import { load, save, take } from "./store";
import "./simulator.css";

/** Milliseconds after a change until the circuit is kept. */
const SAVE_DELAY = 500;
const NOT_KEPT = "This browser does not keep the circuit. Copy a link or save a file before you leave.";

interface Opening {
  run?: boolean;
  /** Milliseconds after which it is stopped. */
  atMost?: number;
  notice?: string;
}

export class SimulatorView {
  readonly element: HTMLElement;
  readonly #panes = new Panes();
  readonly #notice = h("p", { class: "tools-notice", role: "status" });
  readonly #lamp = h("p", { class: "lamp", role: "status" });
  readonly #run = h("button", { class: "button button-run", type: "button" });
  readonly #examples = new ExampleDialog((circuit) => void this.open(circuit));
  readonly #bench: Promise<WorkbenchHandle>;
  #timer: ReturnType<typeof setTimeout> | null = null;
  /** Changed, and not kept yet. */
  #unsaved: Circuit | null = null;
  #opened = false;
  #isRunning = false;
  /** The result of a run that somebody asked for comes to the front, where it is not visible. */
  #bringsResult = false;
  /** Whether somebody has used the panes since the page began to look for a circuit. */
  #isInUse = false;
  /** Whether the circuit that is being opened leaves the view as it is. */
  #staysPut = false;

  constructor(mountWorkbench: SiteOptions["mountWorkbench"]) {
    const keys = createKeys();
    this.#bench = mountWorkbench({
      ...this.#panes.contract,
      show: (name) => {
        if (!this.#staysPut) this.#panes.show(name);
      },
    });
    const skip = button("Skip to the circuit", () => this.#panes.focusCircuit(), "skip");
    const tools = h(
      "header",
      { class: "tools" },
      skip,
      h("a", { class: "bar-name", href: "#top" }, "Ohmic"),
      this.#run,
      button("Examples", () => void this.#examples.show()),
      createMenu(
        button("Copy link", async () => this.#copyLink(await this.#bench)),
        button("Keys", () => keys.showModal(), "tools-keys"),
        // Beside the simulator, so that the circuit stays open.
        h("a", { class: "button", href: `${import.meta.env.BASE_URL}docs/`, target: "_blank" }, "Docs"),
        // A narrow window has no room for the name of the page.
        h("a", { class: "button tools-home", href: "#top" }, "Start page"),
        this.#liveSwitch(),
      ),
      this.#lamp,
      this.#notice,
    );
    const title = h("h1", { class: "visually-hidden" }, "Simulator");
    const windows = [this.#examples.element, keys];
    this.element = h("main", { class: "simulator" }, title, tools, this.#panes.element, ...windows);
    for (const type of ["pointerdown", "keydown"]) {
      this.#panes.element.addEventListener(type, () => (this.#isInUse = true), { capture: true });
    }
    this.#showStatus({ state: "ready", text: "Loading" });
    this.#run.disabled = true;
    this.#bench.then((bench) => this.#connect(bench), () => {
      this.#showStatus({ state: "error", text: "Not loaded" });
      this.#say("The simulator could not be downloaded. Check the connection and load this page again.");
    });
  }

  /** Follows an address. Without a circuit in it, the last one comes back. */
  async follow(options: URLSearchParams): Promise<void> {
    this.#isInUse = false;
    const bench = await this.#bench;
    // The circuit is kept from now on, and choosing it again is a new address.
    history.replaceState(null, "", simulatorAddress());
    const [link, name] = [options.get("circuit"), options.get("example")];
    if (link !== null) {
      const circuit = await decodeCircuit(link);
      if (circuit) return this.#openLink(circuit);
      this.#say("The circuit in this link cannot be read. The link may be cut off.");
    } else if (options.has(HANDED_OVER)) {
      const circuit = checkCircuit(take(HANDED_OVER));
      if (circuit) return this.#open(circuit, { notice: "This netlist came from the documentation. Press Run to simulate it." });
      this.#say("The netlist from the documentation is no longer there. Open it there again.");
    } else if (name !== null) {
      const circuit = await findExample(name);
      if (circuit) return this.#open(circuit, { run: true });
      this.#say("There is no such example.");
    }
    if (this.#opened) return;
    const kept = checkCircuit(load("circuit"));
    // What was wrong with the address stays to be read.
    const notice = this.#notice.textContent;
    if (kept) return this.#open(kept, { notice });
    const first = await findExample("rc-low-pass");
    // Whoever already writes needs no example, and is asked before another circuit comes.
    if (bench.hasEdits()) this.#opened = true;
    else if (first) await this.#open(first, { run: true, notice });
  }

  /** Opens a circuit of this page and runs it. */
  async open(circuit: Circuit): Promise<void> {
    this.#isInUse = false;
    await this.#open(circuit, { run: true });
  }

  async stop(): Promise<void> {
    (await this.#bench).stop();
  }

  destroy(): void {
    this.#keepNow();
    removeEventListener("pagehide", this.#keepNow);
    removeEventListener("keydown", this.#key);
    void this.#bench.then((bench) => bench.destroy());
    this.#panes.destroy();
    this.element.remove();
  }

  #openLink(circuit: Circuit): Promise<void> {
    if (isSmall(circuit)) {
      return this.#open(circuit, { run: true, atMost: LINK_TIME, notice: "This circuit came with the link." });
    }
    return this.#open(circuit, { notice: "This circuit came with the link. Press Run to simulate it." });
  }

  async #open(circuit: Circuit, { notice = "", run = false, atMost }: Opening): Promise<void> {
    const bench = await this.#bench;
    if (this.#opened && bench.hasEdits() && !(await askToReplace())) return;
    this.#opened = true;
    this.#panes.favour(circuit.kind);
    // A circuit that comes by itself does not lead away from what somebody does.
    this.#staysPut = this.#isInUse;
    bench.open(circuit, { run, ...(atMost !== undefined && { atMost }) });
    this.#staysPut = false;
    this.#say(notice);
    this.#keep(circuit);
  }

  #connect(bench: WorkbenchHandle): void {
    this.#run.disabled = false;
    this.#showStatus({ state: "ready", text: "Ready" });
    this.#run.addEventListener("click", () => this.#runOrStop(bench));
    addEventListener("keydown", this.#key);
    addEventListener("pagehide", this.#keepNow);
    bench.on("status", (status) => this.#showStatus(status));
    bench.on("run", () => this.#awaitResult());
    // Whoever goes on with something else does not want to be led away from it.
    const stay = () => (this.#bringsResult = false);
    for (const type of ["pointerdown", "keydown"]) this.#panes.element.addEventListener(type, stay, { capture: true });
    bench.on("result", (result) => {
      // Without waveforms, or with messages only, the numbers are the result.
      const hasWaves = result.sets.some(({ scale, length }) => scale !== null && length > 1);
      if (this.#bringsResult && !hasWaves) this.#panes.show("readings");
      this.#bringsResult = false;
    });
    bench.on("change", (circuit) => {
      // The next result is that of the edit, for which nobody asked.
      stay();
      if (this.#timer) clearTimeout(this.#timer);
      this.#unsaved = circuit;
      this.#timer = setTimeout(this.#keepNow, SAVE_DELAY);
    });
  }

  #runOrStop(bench: WorkbenchHandle): void {
    if (this.#isRunning) return bench.stop();
    bench.run();
  }

  #awaitResult(): void {
    if (this.#staysPut) return;
    this.#bringsResult = true;
    if (this.#panes.narrow) this.#panes.show("scope");
  }

  /** The parts handle these keys where they have the focus; here they work everywhere else. */
  readonly #key = async (event: KeyboardEvent): Promise<void> => {
    if (event.defaultPrevented || !(event.ctrlKey || event.metaKey)) return;
    if (document.documentElement.dataset["view"] !== "simulator" || document.querySelector("dialog[open]")) return;
    if (event.key !== "Enter" && event.key !== ".") return;
    event.preventDefault();
    const bench = await this.#bench;
    if (event.key === ".") bench.stop();
    else bench.run();
  };

  #showStatus({ state, text, isByItself = false }: BenchStatus): void {
    // A run that nobody asked for must not turn Run into Stop under the pointer of somebody who presses it.
    this.#isRunning = state === "running" && !isByItself;
    this.#lamp.dataset["state"] = state;
    if (this.#lamp.textContent !== text) this.#lamp.textContent = text;
    this.#run.textContent = this.#isRunning ? "Stop" : "Run";
    this.#run.title = this.#isRunning ? "Ctrl+." : "Ctrl+Enter";
    this.#run.setAttribute("aria-label", this.#isRunning ? "Stop the simulation" : "Run the circuit");
    this.#run.classList.toggle("button-stop", this.#isRunning);
  }

  #liveSwitch(): HTMLElement {
    const box = h("input", { type: "checkbox" });
    box.checked = load("live") !== false;
    const tell = async () => (await this.#bench).setLive(box.checked);
    box.addEventListener("change", () => {
      save("live", box.checked);
      void tell();
    });
    // A bench that cannot be loaded says so elsewhere.
    tell().catch(() => {});
    return h("label", { class: "tools-live" }, box, "Run after changes");
  }

  /** Keeps the last change, if there is one: after a pause, or when the page is left. */
  readonly #keepNow = (): void => {
    if (this.#unsaved) this.#keep(this.#unsaved);
  };

  #keep(circuit: Circuit): void {
    if (this.#timer) clearTimeout(this.#timer);
    this.#timer = null;
    this.#unsaved = null;
    if (!save("circuit", circuit)) this.#say(NOT_KEPT);
  }

  async #copyLink(bench: WorkbenchHandle): Promise<void> {
    const circuit = bench.getCircuit();
    const packed = await packCircuit(circuit);
    if (packed === null) {
      const place = circuit.kind === "schematic" ? "Drawings" : "File";
      return this.#say(`This circuit is too large for a link. Save it as a file instead: see ${place}.`);
    }
    const address = new URL(simulatorAddress({ circuit: packed }), location.href);
    try {
      await navigator.clipboard.writeText(address.href);
      this.#say("The link is copied. It holds the whole circuit.");
    } catch {
      history.replaceState(null, "", address);
      this.#say("The link is now the address of this page. Copy it from there.");
    }
  }

  #say(text: string): void {
    this.#notice.textContent = text;
  }
}

function button(title: string, act: () => void, name = ""): HTMLElement {
  const element = h("button", { class: `button ${name}`.trim(), type: "button" }, title);
  element.addEventListener("click", act);
  return element;
}

/** A drawing by its name, or a deck by its path. */
async function findExample(name: string): Promise<Circuit | null> {
  const [{ SCHEMATIC_EXAMPLES }, { findDeck }] = await Promise.all([
    import("../../schematic"),
    import("../../examples/decks"),
  ]);
  const drawing = SCHEMATIC_EXAMPLES.find(({ id }) => id === name);
  if (drawing) return { kind: "schematic", schematic: drawing.document };
  const netlist = findDeck(name);
  return netlist && { kind: "netlist", netlist };
}
