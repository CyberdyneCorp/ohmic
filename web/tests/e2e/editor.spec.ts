import { readFile } from "node:fs/promises";
import { expect, type Locator, type Page, test } from "@playwright/test";
import { expectGoodPage, open, openExample, readings, run, show, status, write } from "./helpers";

const DIVIDER = "Divider\nV1 in 0 10\nR1 in out 1k\nR2 out 0 1k\n.op\n.end\n";

const paper = (page: Page) => page.getByRole("textbox", { name: "Netlist" });
const button = (page: Page, name: string) => page.getByRole("button", { name, exact: true });
const finished = (page: Page) => expect(status(page)).toHaveText("Finished", { timeout: 20_000 });

async function command(page: Page, name: string | RegExp): Promise<void> {
  await button(page, "File").click();
  await page.getByRole("menuitem", { name }).click();
}

/** The whole element is on the screen, and nothing covers its middle. */
async function expectVisible(element: Locator): Promise<void> {
  await expect(element).toBeInViewport({ ratio: 0.99 });
}

let check = () => {};

test.beforeEach(async ({ page }) => {
  check = await open(page);
  await show(page, "Netlist");
});

test.afterEach(() => check());

test("Ctrl+Enter runs the netlist and adds no line", async ({ page }) => {
  await write(page, DIVIDER);
  await paper(page).press("Control+Enter");
  await finished(page);
  await show(page, "Results");
  await expect(readings(page).getByRole("region", { name: "Operating point" })).toContainText("5.000");
  await expect(page.locator(".cm-line")).toHaveCount(DIVIDER.split("\n").length);
});

test("commands, models and nodes are suggested, and Enter still ends a line", async ({ page }) => {
  await write(page, "Title\n.model fast npn(bf=200)\n");
  await paper(page).press("Control+End");
  await page.keyboard.type(".tra");
  const options = page.getByRole("listbox").getByRole("option");
  await expect(options.first()).toContainText(".tran");
  await expectVisible(page.getByRole("listbox"));
  await page.keyboard.press("Tab");
  // The values are fields of a template.
  await page.keyboard.type("1u");
  await page.keyboard.press("Tab");
  await page.keyboard.type("1m");
  await page.keyboard.press("Enter");
  await page.keyboard.type("Q1 c b 0 fa");
  await expect(options.first()).toContainText("fast");
  await page.keyboard.press("Enter");
  await page.keyboard.type("* end");
  await expect(page.locator(".cm-line")).toHaveText([
    ...["Title", ".model fast npn(bf=200)", ".tran 1u 1m", "Q1 c b 0 fa", "* end"],
  ]);
});

test("the pointer over a command explains it", async ({ page, isMobile }) => {
  test.skip(isMobile, "a phone has no pointer; the line below the editor explains the statement");
  await write(page, DIVIDER);
  await page.locator(".cm-line").getByText(".op", { exact: true }).hover();
  await expect(page.locator(".cm-tooltip-hover")).toContainText(/operating point/i);
});

test("a message leads to its exact place", async ({ page }) => {
  await write(page, "Mistake\nV1 a 0 1\nR1 a 0 4k7\n.op\n");
  await expect(page.locator(".cm-lintRange-error")).toHaveText("4k7");
  await page.getByRole("list", { name: "Messages" }).getByRole("button", { name: /Line 3/ }).click();
  await expect(paper(page)).toBeFocused();
  await page.keyboard.type("4.7k");
  await expect(page.locator(".cm-line").nth(2)).toHaveText("R1 a 0 4.7k");
  await expect(page.locator(".cm-lintRange-error")).toHaveCount(0);
});

test("a second file works with .include, and its mistakes lead into it", async ({ page }) => {
  await write(page, "Include\nV1 a 0 1\n.include parts.lib\n.op\n");
  await button(page, "New file").click();
  await page.getByLabel("Path for .include").fill("parts.lib");
  await button(page, "OK").click();
  await write(page, "R1 a 0 1x2\n");
  await page.getByRole("tab", { name: "Main file" }).click();
  await expect(page.locator(".cm-line").first()).toHaveText("Include");
  await page.getByRole("list", { name: "Messages" }).getByRole("button", { name: /parts\.lib/ }).click();
  await expect(page.getByRole("tab", { name: /parts\.lib/ })).toHaveAttribute("aria-selected", "true");
  await page.keyboard.type("2k");
  await expect(page.locator(".cm-line").first()).toHaveText("R1 a 0 2k");
  await run(page);
  await finished(page);
  await expect(readings(page)).toContainText("-500.0");
  await show(page, "Netlist");
  await command(page, "Remove parts.lib");
  await expect(page.getByRole("list", { name: "Messages" })).toContainText("parts.lib");
});

test("an example opens, runs and explains itself", async ({ page }) => {
  await page.locator(".tools").getByRole("button", { name: "Examples" }).click();
  const dialog = page.getByRole("dialog");
  await expect(dialog.getByRole("button", { name: /Voltage divider/ })).toBeVisible();
  await expectGoodPage(page);
  await dialog.getByPlaceholder("Search").fill("rectifier");
  await expect(dialog.getByRole("button", { name: /Voltage divider/ })).toBeHidden();
  await dialog.getByRole("button", { name: /Half-wave rectifier/ }).click();
  await expect(dialog).toBeHidden();
  await finished(page);
  await show(page, "Netlist");
  await expect(page.locator(".cm-line").first()).toContainText("rectifier");
});

test("find and replace changes all matches", async ({ page }) => {
  await write(page, DIVIDER);
  await command(page, /Find and replace/);
  await page.getByPlaceholder("Find").fill("out");
  await page.getByPlaceholder("Replace").fill("mid");
  await button(page, "Replace all").click();
  await expectGoodPage(page);
  await expect(page.locator(".cm-line").nth(2)).toHaveText("R1 in mid 1k");
  await expect(page.locator(".cm-line").nth(3)).toHaveText("R2 mid 0 1k");
});

test("a subcircuit folds", async ({ page }) => {
  await write(page, "Fold\n.subckt half in out\nR1 in out 1k\nR2 out 0 1k\n.ends\nV1 a 0 1\n");
  await page.getByTitle("Fold", { exact: true }).click();
  await expect(page.locator(".cm-content")).not.toContainText("R2 out 0 1k");
  await expect(page.locator(".cm-content")).toContainText("V1 a 0 1");
});

test("a netlist survives a reload", async ({ page }) => {
  await write(page, "My amplifier\nR1 a 0 1k\n");
  await expect(page.getByText("Kept in this browser")).toBeVisible();
  await page.reload();
  await show(page, "Netlist");
  await expect(page.locator(".cm-line").first()).toHaveText("My amplifier");
  // Another circuit takes its place only after a question, and it can come back.
  await openExample(page, "Voltage divider");
  const question = page.getByRole("dialog", { name: "Replace your netlist?" });
  await question.getByRole("button", { name: "Keep my netlist" }).click();
  await expect(page.locator(".cm-line").first()).toHaveText("My amplifier");
  await openExample(page, "Voltage divider");
  await question.getByRole("button", { name: "Open the other circuit" }).click();
  await finished(page);
  await show(page, "Netlist");
  await expect(page.locator(".cm-line").first()).not.toHaveText("My amplifier");
  await command(page, /Restore My amplifier/);
  await expect(page.locator(".cm-line").first()).toHaveText("My amplifier");
});

test("files are opened, dropped and saved", async ({ page }) => {
  await page.getByLabel("Files", { exact: true }).and(page.locator("input")).setInputFiles({
    name: "divider.cir",
    mimeType: "text/plain",
    buffer: Buffer.from(DIVIDER.replaceAll("\n", "\r\n")),
  });
  await expect(page.locator(".cm-line").first()).toHaveText("Divider");

  const data = await page.evaluateHandle(() => {
    const transfer = new DataTransfer();
    transfer.items.add(new File([".model fast npn(bf=200)\n"], "fast.lib"));
    return transfer;
  });
  await page.locator(".cm-content").dispatchEvent("drop", { dataTransfer: data });
  await expect(page.getByRole("tab", { name: "fast.lib" })).toHaveAttribute("aria-selected", "true");
  await expect(page.locator(".cm-line").first()).toHaveText(".model fast npn(bf=200)");

  await page.getByRole("tab", { name: "Main file" }).click();
  const saved = page.waitForEvent("download");
  await command(page, "Save divider.cir");
  const download = await saved;
  expect(download.suggestedFilename()).toBe("divider.cir");
  expect(await readFile(await download.path(), "utf8")).toBe(DIVIDER);
});

/** A drawing of the tests of the reader. */
async function board(name: string): Promise<{ name: string; mimeType: string; buffer: Buffer }> {
  const buffer = await readFile(new URL(`../../../crates/ohmic-kicad/tests/boards/${name}`, import.meta.url));
  return { name, mimeType: "text/plain", buffer };
}

test("a schematic of KiCad becomes a netlist with its library", async ({ page }) => {
  const input = page.getByLabel("Files", { exact: true }).and(page.locator("input"));
  await input.setInputFiles([await board("sheets.kicad_sch")]);
  await expect(page.locator(".editor-notice")).toContainText("sheets_inner.kicad_sch");
  await expect(page.locator(".editor-notice")).toContainText("open it together with the drawing");

  const names = ["models.kicad_sch", "models.kicad_pro", "models.lib"];
  await input.setInputFiles(await Promise.all(names.map(board)));
  await expect(page.locator(".cm-line").first()).toHaveText(".title KiCad schematic");
  await expect(page.locator(".editor-notice")).toContainText("the netlist of the schematic");
  await expect(page.getByRole("tab", { name: "models.lib" })).toBeVisible();
  await expect(page.getByRole("tab", { name: /kicad/ })).toHaveCount(0);
  await run(page);
  await finished(page);
});

test("a model in Verilog-A is dropped beside the netlist that names it", async ({ page }) => {
  await write(page, 'Own model\n.hdl "double.va"\n.model m double\nI1 0 a 1m\nN1 a 0 m r=3k\n.op\n.end\n');
  const data = await page.evaluateHandle(() => {
    const lines = [
      ...['`include "disciplines.vams"', "module double(p, n);", "inout p, n; electrical p, n;"],
      ...["parameter real r = 1k;", "analog V(p, n) <+ 2 * r * I(p, n);", "endmodule", ""],
    ];
    const transfer = new DataTransfer();
    transfer.items.add(new File([lines.join("\n")], "double.va"));
    return transfer;
  });
  await page.locator(".cm-content").dispatchEvent("drop", { dataTransfer: data });
  await expect(page.getByRole("tab", { name: "double.va" })).toHaveAttribute("aria-selected", "true");
  await run(page);
  await finished(page);
  await show(page, "Results");
  await expect(readings(page).getByRole("region", { name: "Operating point" })).toContainText("6.000");
});

test("the IBIS file of a chip comes with an example or is dropped", async ({ page }) => {
  await openExample(page, "A clock from chip to chip over a trace");
  await show(page, "Netlist");
  await page.getByRole("tab", { name: "io_cell.ibs" }).click();
  await expect(page.locator(".cm-line").filter({ hasText: "[Component]" }).locator("span").first()).toHaveText("[Component]");
  await expect(page.locator(".cm-content")).toHaveAttribute("spellcheck", "false");
  await run(page);
  await finished(page);

  await show(page, "Netlist");
  await page.getByRole("tab", { name: "Main file" }).click();
  await write(page, 'Own chip\nV1 in 0 1\nB1 vdd 0 out in file="own.ibs" pin=7\nR1 out 0 100\n.op\n.end\n');
  const data = await page.evaluateHandle(() => {
    const table = (sign: string) => ["0 0 NA NA", `6 ${sign}60m NA NA`];
    const lines = [
      ...["[IBIS Ver] 4.2", "[File Name] own.ibs", "[Component] Own", "[Manufacturer] Me", "[Package]"],
      ...["R_pkg 0 NA NA", "L_pkg 0 NA NA", "C_pkg 0 NA NA", "[Pin] signal model", "7 Q OUT"],
      ...["[Model] OUT", "Model_type Output", "C_comp 1p NA NA", "[Voltage Range] 3 NA NA"],
      ...["[Pulldown]", "-3 -30m NA NA", ...table(""), "[Pullup]", "-3 30m NA NA", ...table("-")],
      ...["[Ramp]", "dV/dt_r 1/1n NA NA", "dV/dt_f 1/1n NA NA", "[End]", ""],
    ];
    const transfer = new DataTransfer();
    transfer.items.add(new File([lines.join("\n")], "own.ibs"));
    return transfer;
  });
  await page.locator(".cm-content").dispatchEvent("drop", { dataTransfer: data });
  await expect(page.getByRole("tab", { name: "own.ibs" })).toHaveAttribute("aria-selected", "true");
  await run(page);
  await finished(page);
  await show(page, "Results");
  // 100 ohms inside and 100 ohms outside share 3 V.
  await expect(readings(page).getByRole("region", { name: "Operating point" })).toContainText("1.500");
});

test("an example brings its model in Verilog-A", async ({ page }) => {
  await openExample(page, "Varistor in Verilog-A");
  await show(page, "Netlist");
  await expect(page.getByRole("tab", { name: "varistor.va" })).toBeVisible();
  await run(page);
  await finished(page);
  await show(page, "Results");
  await expect(readings(page)).toContainText("704.1");
});

test("an example brings its module in Verilog", async ({ page }) => {
  await openExample(page, "Successive approximation converter");
  await show(page, "Netlist");
  await expect(page.getByRole("tab", { name: "sar_converter.v" })).toBeVisible();
  await run(page);
  await finished(page);
  await show(page, "Results");
  await expect(readings(page)).toContainText("4.508");
});

test("SystemVerilog comes from an example or a dropped file", async ({ page }) => {
  await openExample(page, "Voltmeter with two slopes and its logic in SystemVerilog");
  await show(page, "Netlist");
  await expect(page.getByRole("tab", { name: "dual_slope.sv" })).toBeVisible();
  await run(page);
  await finished(page);
  await show(page, "Results");
  await expect(readings(page)).toContainText("87 us: 2.05 V");
  await show(page, "Netlist");
  await write(page, 'Own module\n.hdl "invert.sv"\nV1 a 0 5\nN1 a y invert\nR1 y 0 1k\n.op\n.end\n');
  const data = await page.evaluateHandle(() => {
    const transfer = new DataTransfer();
    const text = "module invert(input logic a, output logic y);\n  always_comb y = !a;\nendmodule\n";
    transfer.items.add(new File([text], "invert.sv"));
    return transfer;
  });
  await page.locator(".cm-content").dispatchEvent("drop", { dataTransfer: data });
  await expect(page.getByRole("tab", { name: "invert.sv" })).toHaveAttribute("aria-selected", "true");
  await expect(page.locator(".cm-content .netlist-keyword", { hasText: "always_comb" })).toBeVisible();
  await run(page);
  await finished(page);
  await show(page, "Results");
  await expect(readings(page).getByRole("region", { name: "Operating point" })).toContainText("v(y)");
});

test("an example brings its modules with analog and digital parts", async ({ page }) => {
  await openExample(page, "Converter with analog and digital Verilog-AMS");
  await show(page, "Netlist");
  await expect(page.getByRole("tab", { name: "mixed_converter.vams" })).toBeVisible();
  await run(page);
  await finished(page);
  await show(page, "Results");
  await expect(readings(page)).toContainText("4.492");
});

test("results are saved as CSV", async ({ page }) => {
  await write(page, "RC\nV1 a 0 sin(0 1 1k)\nR1 a b 1k\nC1 b 0 1u\n.tran 10u 1m\n.four 1k v(b)\n");
  await run(page);
  await finished(page);
  await show(page, "Results");
  await expect(readings(page).getByRole("table").first()).toBeVisible();
  await expectGoodPage(page);
  const saved = page.waitForEvent("download");
  await button(page, "Save as CSV").click();
  const lines = (await readFile(await (await saved).path(), "utf8")).trim().split("\n");
  expect(lines[0]).toMatch(/time/);
  expect(lines.length).toBeGreaterThan(50);
});

test("the menu works from the keyboard", async ({ page }) => {
  await button(page, "File").focus();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("menuitem").first()).toBeFocused();
  await expectVisible(page.getByRole("menu"));
  await expectGoodPage(page);
  await page.keyboard.press("ArrowDown");
  await expect(page.getByRole("menuitem").nth(1)).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(button(page, "File")).toBeFocused();
});
