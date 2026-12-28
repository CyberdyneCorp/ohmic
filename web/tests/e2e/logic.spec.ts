/** Gates and blocks with Verilog in the drawing. */

import { expect, type Page, test } from "@playwright/test";
import { expectGoodPage, lamp, netlist, open, openExample, readings, run, scope, show } from "./helpers";

const sheet = (page: Page) => page.getByRole("application", { name: "Drawing" });

/** Selects a part by keyboard. */
async function select(page: Page, name: string): Promise<void> {
  await sheet(page).focus();
  const field = page.getByRole("textbox", { name: "Name", exact: true });
  const isSelected = async () => (await field.isVisible()) && (await field.inputValue()) === name;
  for (let step = 0; step < 40 && !(await isSelected()); step++) {
    await page.keyboard.press(".");
    await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
  }
  await expect(field).toHaveValue(name);
}

test("a counter lights LEDs, and its Verilog can be changed below the sheet", async ({ page }) => {
  const check = await open(page);
  await openExample(page, "Counter with LEDs");
  await expect(lamp(page)).toHaveText(/^Finished in/);
  await expect(scope(page).locator(".scope-values")).toContainText("n1.q");
  await show(page, "Schematic");
  await expect(sheet(page).locator(".sch-wire.bus").first()).toBeAttached();
  await select(page, "N1");
  const source = page.getByRole("textbox", { name: "Source" });
  await expect(source).toHaveAccessibleDescription("Pins: clk, q[3:0]");
  await expectGoodPage(page);
  await source.fill((await source.inputValue()).replace("input clk,", "input clk, reset,"));
  await expect(source).toHaveAccessibleDescription("Pins: clk, reset, q[3:0]");
  await source.fill("module counter(input clk, output [f(3):0] q); endmodule");
  await expect(source).toHaveAttribute("aria-invalid", "true");
  await expect(source).toHaveAccessibleDescription(/how many bits q has cannot be told/);
  await expectGoodPage(page);
  check();
});

test("a file of Verilog gives a block its pins and its name", async ({ page }) => {
  const check = await open(page);
  await openExample(page, "Counter with LEDs");
  await show(page, "Schematic");
  await select(page, "N1");
  const chooser = page.waitForEvent("filechooser");
  await page.getByRole("button", { name: "Open a file of Verilog" }).click();
  const text = "module gray(input clk, output [3:0] q);\n  reg [3:0] n = 0;\n  always @(posedge clk) n <= n + 1;\n  assign q = n ^ (n >> 1);\nendmodule\n";
  await (await chooser).setFiles({ name: "gray code.v", mimeType: "text/plain", buffer: Buffer.from(text) });
  await expect(page.getByRole("textbox", { name: "File", exact: true })).toHaveValue("gray_code.v");
  await expect(page.getByRole("textbox", { name: "Module", exact: true })).toHaveValue("gray");
  // It only runs by itself if the first run was quick, which a busy machine does not grant.
  await run(page);
  await expect(lamp(page)).toHaveText(/^Finished in/);
  await show(page, "Netlist");
  await expect(page.getByRole("tab", { name: "gray_code.v" })).toBeVisible();
  expect(await netlist(page)).toContain("q3 q2 q1 q0 gray");
  check();
});

test("gates stay gates when the netlist becomes a drawing", async ({ page }) => {
  const check = await open(page);
  await openExample(page, "Oscillator with gates");
  await expect(readings(page)).toContainText("period");
  await show(page, "Schematic");
  await show(page, "Netlist");
  await page.getByRole("tab", { name: "gates.v" }).click();
  await expect(page.locator(".cm-content")).toContainText("module inverter");
  await page.getByRole("tab", { name: "Main file" }).click();
  expect(await netlist(page)).toContain("nand2 delay=10000");
  await page.locator(".cm-line", { hasText: "R1 drive ramp 1k" }).click();
  await page.keyboard.press("End");
  await page.keyboard.press("Backspace");
  await page.keyboard.insertText("50");
  await page.locator('[data-pane="netlist"]').getByRole("button", { name: "Draw it" }).click();
  await expect(page.locator('[data-pane="schematic"]')).toContainText("Drawn from the netlist");
  // Only boxes write the names of their pins.
  await expect(sheet(page).locator(".sch-part")).not.toHaveCount(0);
  await expect(sheet(page).locator(".sch-pin")).toHaveCount(0);
  // It only runs by itself if the first run was quick, which a busy machine does not grant.
  await run(page);
  await expect(lamp(page)).toHaveText(/^Finished in/);
  check();
});
