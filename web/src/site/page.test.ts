/** The page as it is built, and what it says. */

import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { count } from "../../scripts/histogram";
import { assemble } from "../../scripts/page";
import { readSpeeds } from "../../scripts/speed";
import { drawing, screen } from "../../scripts/terminal.mjs";
import type { Simulator } from "../contracts";
import { mountSite } from "./index";
import { parseRoute, simulatorAddress } from "./router";

const root = join(import.meta.dirname, "../../..");
const html = assemble(readFileSync(join(root, "web/index.html"), "utf8"));
const performance = readFileSync(join(root, "docs/performance.md"), "utf8");

beforeEach(() => {
  document.body.innerHTML = /<body>([\s\S]*)<\/body>/.exec(html)?.[1] ?? "";
});

afterEach(() => vi.unstubAllGlobals());

test("links into the page and into the repository lead somewhere", () => {
  expect(html).not.toContain("<!-- @");
  for (const link of document.querySelectorAll<HTMLAnchorElement>("a[href]")) {
    const href = link.getAttribute("href") ?? "";
    const [, path] = /^https:\/\/github\.com\/CyberdyneCorp\/ohmic\/(?:blob|tree)\/main\/(.+)$/.exec(href) ?? [];
    if (path) expect(existsSync(join(root, path)), href).toBe(true);
    if (/^#\w/.test(href)) expect(document.getElementById(href.slice(1)), href).not.toBeNull();
  }
});

test("every symbol that is used exists", () => {
  for (const use of document.querySelectorAll("use")) {
    const href = use.getAttribute("href") ?? "";
    expect(document.getElementById(href.slice(1)), href).not.toBeNull();
  }
});

test("the numbers of the study are read, and the page counts them as it does", () => {
  const speeds = readSpeeds(performance);
  expect(speeds).toHaveLength(18);
  expect(speeds.every(({ ohmic, ngspice }) => ohmic > 0 && ngspice > 0)).toBe(true);
  expect(speeds.find(({ circuit }) => circuit.startsWith("Ring"))?.ngspice).toBe(179);
  const ratios = speeds.map(({ ohmic, ngspice }) => ohmic / ngspice);
  expect(ratios.filter((ratio) => ratio < 0.96)).toHaveLength(12);
  expect(ratios.filter((ratio) => ratio > 1.05)).toHaveLength(5);
  expect(document.querySelectorAll(".speed tbody tr")).toHaveLength(18);
});

test("values fall into the bins of the histogram", () => {
  const bins = count([0.6801, 0.7072, 0.7073]);
  expect(bins[0]).toBe(1);
  expect(bins[10]).toBe(2);
  expect(() => count([0.5])).toThrow();
});

test("a recorded terminal is drawn as text and lines", () => {
  const defaults = { ink: "#ffffff", ground: "#000000" };
  const cells = screen("\x1b[2J\x1b[2;3H\x1b[1;38;2;255;0;16ma<b\x1b[0m─⠁", 8, 3, defaults);
  expect(cells[1]?.map(({ text }) => text).join("")).toBe("  a<b─⠁ ");
  const picture = drawing(cells, "Test");
  expect(picture).toContain('textLength="25.2" fill="#ff0010" font-weight="700">a&lt;b</text>');
  expect(picture).toContain('stroke="#ffffff"');
});

test("the address chooses between the page and the simulator", () => {
  expect(parseRoute("")).toEqual({ view: "page" });
  expect(parseRoute("#devices")).toEqual({ view: "page" });
  const route = parseRoute(simulatorAddress({ example: "amplifiers/cascode" }));
  expect(route.view === "simulator" && route.options.get("example")).toBe("amplifiers/cascode");
});

test("the instrument starts with the circuit of its knobs", () => {
  vi.stubGlobal("Worker", class {});
  const run = vi.fn(() => new Promise<never>(() => {}));
  const simulator = { check: vi.fn(), run, stop: vi.fn(), dispose: vi.fn() } satisfies Simulator;
  const app = document.querySelector("#app") as HTMLElement;
  const site = mountSite(app, { simulator, mountWorkbench: vi.fn() });
  const [request] = run.mock.calls[0] as unknown as [{ netlist: { text: string } }];
  expect(request.netlist.text).toContain("C1 out 0   100n");
  expect(app.querySelectorAll(".knob").length).toBeGreaterThanOrEqual(2);
  expect(app.querySelector('[data-circuit="ringing"] [data-value="0"]')?.textContent).toBe("39 Ω");
  site.destroy();
  expect(app.childElementCount).toBe(0);
});
