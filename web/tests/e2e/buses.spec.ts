import { readFileSync } from "node:fs";
import { expect, type Locator, type Page, test } from "@playwright/test";
import { expectGoodPage, open, openExample, run, scope as pane, show, status } from "./helpers";

/** Runs the converter with successive approximation, whose logic is a Verilog module. */
async function converter(page: Page): Promise<{ scope: Locator; check: () => void }> {
  const check = await open(page);
  await openExample(page, "Successive approximation converter");
  await run(page);
  await expect(status(page)).toHaveText("Finished", { timeout: 30_000 });
  await show(page, "Oscilloscope");
  return { scope: pane(page), check };
}

const button = (scope: Locator, name: string) => scope.getByRole("button", { name, exact: true });
const TRIAL = "x1.n1.trial";
const RESULT = "x1.n1.result";

/** Pictures for people to look at, if a folder for them is given: of the screen, and of a control. */
async function pictures(scope: Locator, name: string, control: Locator): Promise<void> {
  const folder = process.env["PICTURES"];
  if (!folder) return;
  for (const [part, target] of Object.entries({ screen: scope.locator("canvas"), control })) {
    await target.scrollIntoViewIfNeeded();
    await scope.screenshot({ path: `${folder}/${test.info().project.name}-${name}-${part}.png` });
  }
}

test("vectors of modules are buses beside the voltages", async ({ page }) => {
  const { scope, check } = await converter(page);
  await expect(scope.locator("canvas")).toHaveAttribute("aria-label", new RegExp(`v\\(out\\), .*${RESULT}`));
  const values = scope.getByRole("group", { name: `Values of ${RESULT} on the screen` });
  // The first sample is code 128, which is there after nine clocks.
  await expect(values.getByRole("row").nth(2)).toContainText("80");
  await scope.getByRole("combobox", { name: `Values of ${RESULT}` }).selectOption("unsigned");
  await expect(values.getByRole("row").nth(2)).toContainText("128");
  await expect(values).toContainText("more");
  await pictures(scope, "all", button(scope, `Bits of ${RESULT}`));
  await expectGoodPage(page);
  check();
});

test("a bus opens into bits, and cursors read it, with the keyboard alone", async ({ page }) => {
  const { scope } = await converter(page);
  await button(scope, `Bits of ${TRIAL}`).focus();
  await page.keyboard.press("Enter");
  await expect(button(scope, `Bits of ${TRIAL}`)).toHaveAttribute("aria-pressed", "true");
  await scope.getByRole("combobox", { name: `Values of ${TRIAL}` }).focus();
  await page.keyboard.press("b");
  await scope.getByRole("group", { name: /^Screen/ }).focus();
  for (let step = 0; step < 7; step++) await page.keyboard.press("+");
  await button(scope, "Cursors").focus();
  await page.keyboard.press("Enter");
  const cursors = scope.getByRole("table", { name: "Cursors", exact: true });
  await expect(cursors.getByRole("row", { name: `${TRIAL}[7]` })).toBeVisible();
  await expect(cursors.getByRole("row", { name: /^x1\.n1\.trial [01]{8} [01]{8}/ })).toBeVisible();
  await scope.getByRole("slider", { name: "Cursor A" }).focus();
  for (let step = 0; step < 5; step++) await page.keyboard.press("ArrowRight");
  await expect(cursors.getByRole("row", { name: /^x1\.n1\.trial [01]{8} [01]{8}/ })).toBeVisible();
  await pictures(scope, "bits", cursors.getByRole("row").last());
  await expectGoodPage(page);
});

test("signals become a bus, and a file has every change", async ({ page }) => {
  const { scope } = await converter(page);
  const bits = scope.getByRole("textbox", { name: "Bits, the highest first" });
  await bits.fill("both=above,sample");
  await bits.press("Enter");
  await expect(scope.getByText("All 6 channels are in use. Remove one first.")).toBeVisible();
  await button(scope, "Remove v(in)").click();
  await bits.fill("x1.nothing[7:0]");
  await bits.press("Enter");
  await expect(scope.getByText(/There are no nodes/)).toBeVisible();
  await expect(bits).toHaveAttribute("aria-invalid", "true");
  await pictures(scope, "mistake", bits);
  await expectGoodPage(page);
  await bits.fill("both=above,sample");
  await button(scope, "Show").click();
  await expect(scope.getByRole("combobox", { name: "Values of both" })).toBeVisible();

  const waiting = page.waitForEvent("download");
  await button(scope, "VCD").click();
  const download = await waiting;
  expect(download.suggestedFilename()).toMatch(/^successive-approximation.*\.vcd$/);
  const text = readFileSync(await download.path(), "utf8");
  expect(text).toMatch(/\$scope module n1 \$end\n(\$var .*\n)*\$var wire 8 \S+ result \[7:0\] \$end/);
  expect(text).toMatch(/\$var wire 2 \S+ both \[1:0\] \$end/);
  expect(text).toMatch(/\$var real 64 \S+ out \$end/);
});

test("real numbers on nets stand beside the voltages", async ({ page }) => {
  const check = await open(page);
  await openExample(page, "Sigma-delta modulator");
  await run(page);
  await expect(status(page)).toHaveText("Finished", { timeout: 30_000 });
  await show(page, "Oscilloscope");
  await expect(pane(page).locator("canvas")).toHaveAttribute("aria-label", /v\(in\).*v\(level\)/);
  await expectGoodPage(page);
  check();
});
