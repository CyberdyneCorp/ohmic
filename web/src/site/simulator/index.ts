/** The simulator as a view of its own: a tool bar, and the workbench in panes. */

import type { Circuit, SiteOptions, WorkbenchHandle } from "../../contracts";
import { h } from "../../dom";
import { simulatorAddress } from "../router";
import { EXAMPLES } from "./examples";
import { checkCircuit, decodeCircuit, encodeCircuit, MOST_LINK } from "./link";
import { Panes } from "./panes";
import { rcCircuit } from "./start";
import { load, save } from "./store";
import "./simulator.css";

/** Milliseconds after a change until the circuit is kept. */
const SAVE_DELAY = 500;

export class SimulatorView {
  readonly element: HTMLElement;
  readonly #panes = new Panes();
  readonly #notice = h("p", { class: "tools-notice", role: "status" });
  readonly #run = h("button", { class: "button button-run", type: "button", "aria-label": "Run the circuit" }, "Run");
  readonly #bench: Promise<WorkbenchHandle>;
  #timer: ReturnType<typeof setTimeout> | null = null;
  #opened = false;

  constructor(mountWorkbench: SiteOptions["mountWorkbench"]) {
    const tools = h("header", { class: "tools" });
    const title = h("h1", { class: "visually-hidden" }, "Simulator");
    this.element = h("main", { class: "simulator" }, title, tools, this.#panes.element);
    this.#bench = mountWorkbench(this.#panes.element, this.#panes.contract);
    tools.append(
      h("a", { class: "bar-name", href: "#top" }, "Ohmic"),
      this.#run,
      this.#examples(),
      this.#tool("Copy link", (bench) => this.#copyLink(bench)),
      this.#tool("Save", (bench) => this.#download(bench)),
      this.#notice,
    );
    this.#run.disabled = true;
    this.#bench.then((bench) => this.#connect(bench), () => {
      this.#say("The simulator could not be loaded. Check the connection and open this page again.");
    });
  }

  /** Follows an address. Without a circuit in it, the last one comes back. */
  async follow(options: URLSearchParams): Promise<void> {
    const bench = await this.#bench;
    // The circuit is kept from now on, and choosing it again is a new address.
    history.replaceState(null, "", simulatorAddress());
    const [link, name] = [options.get("circuit"), options.get("example")];
    if (link !== null) {
      const circuit = await decodeCircuit(link);
      if (circuit) return this.#open(bench, circuit, "This circuit came with the link. Press Run to simulate it.");
      this.#say("The circuit in this link cannot be read. The link may be cut off.");
    } else if (name !== null) {
      const example = EXAMPLES.find((one) => one.name === name);
      if (example) return this.open({ kind: "netlist", netlist: { text: example.text, files: {} } });
      this.#say("There is no such example.");
    }
    if (this.#opened) return;
    this.#open(bench, checkCircuit(load("circuit")) ?? { kind: "schematic", schematic: rcCircuit });
  }

  /** Opens a circuit of this page and runs it. */
  async open(circuit: Circuit): Promise<void> {
    const bench = await this.#bench;
    this.#open(bench, circuit);
    bench.run();
    if (this.#panes.narrow) this.#panes.show("scope");
  }

  async stop(): Promise<void> {
    (await this.#bench).stop();
  }

  destroy(): void {
    if (this.#timer) clearTimeout(this.#timer);
    void this.#bench.then((bench) => bench.destroy());
    this.#panes.destroy();
    this.element.remove();
  }

  #open(bench: WorkbenchHandle, circuit: Circuit, notice = ""): void {
    this.#opened = true;
    bench.open(circuit);
    save("circuit", circuit);
    this.#panes.show(circuit.kind);
    this.#say(notice);
  }

  #connect(bench: WorkbenchHandle): void {
    let running = false;
    this.#run.disabled = false;
    this.#run.addEventListener("click", () => {
      if (running) return bench.stop();
      bench.run();
      if (this.#panes.narrow) this.#panes.show("scope");
    });
    bench.on("running", (now) => {
      running = now;
      this.#run.textContent = now ? "Stop" : "Run";
      this.#run.setAttribute("aria-label", now ? "Stop the simulation" : "Run the circuit");
      this.#run.classList.toggle("button-stop", now);
    });
    bench.on("result", (result) => {
      // Without waveforms, or with messages only, the numbers are the result.
      const hasWaves = result.sets.some(({ scale, length }) => scale !== null && length > 1);
      if (this.#panes.narrow && !hasWaves) this.#panes.show("readings");
    });
    bench.on("change", (circuit) => {
      if (this.#timer) clearTimeout(this.#timer);
      this.#timer = setTimeout(() => save("circuit", circuit), SAVE_DELAY);
    });
  }

  #tool(title: string, act: (bench: WorkbenchHandle) => void): HTMLElement {
    const button = h("button", { class: "button", type: "button" }, title);
    button.addEventListener("click", async () => act(await this.#bench));
    return button;
  }

  #examples(): HTMLElement {
    const groups = [...new Set(EXAMPLES.map(({ group }) => group))].map((group) => {
      const options = EXAMPLES.filter((one) => one.group === group);
      return h("optgroup", { label: group }, ...options.map(({ name, title }) => h("option", { value: name }, title)));
    });
    const attributes = { class: "field", "aria-label": "Open an example" };
    const menu = h("select", attributes, h("option", { value: "" }, "Examples"), ...groups);
    menu.addEventListener("change", () => {
      if (menu.value) location.hash = simulatorAddress({ example: menu.value });
      menu.value = "";
    });
    return menu;
  }

  async #copyLink(bench: WorkbenchHandle): Promise<void> {
    const address = new URL(simulatorAddress({ circuit: await encodeCircuit(bench.getCircuit()) }), location.href);
    if (address.href.length > MOST_LINK) return this.#say("This circuit is too large for a link. Save the netlist instead.");
    try {
      await navigator.clipboard.writeText(address.href);
      this.#say("The link is copied. It holds the whole circuit.");
    } catch {
      history.replaceState(null, "", address);
      this.#say("The link is now the address of this page. Copy it from there.");
    }
  }

  #download(bench: WorkbenchHandle): void {
    const url = URL.createObjectURL(new Blob([bench.getNetlist().text], { type: "text/plain" }));
    h("a", { href: url, download: "circuit.cir" }).click();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
  }

  #say(text: string): void {
    this.#notice.textContent = text;
  }
}
