import { expect, type Page, test } from "@playwright/test";
import { expectGoodPage, open, show, status } from "./helpers";

const instrument = (page: Page) => page.locator('[data-demo="instrument"]');
const lamp = (page: Page) => instrument(page).locator(".lamp");

/** Scrolls through the page, so that every example starts, and waits until all are live. */
async function startAll(page: Page): Promise<void> {
  for (const demo of await page.locator("[data-demo]").all()) {
    await demo.scrollIntoViewIfNeeded();
    await expect(demo.locator(".lamp")).toHaveAttribute("data-state", "live");
  }
}

test("the instrument simulates, and again when a knob turns", async ({ page }) => {
  const check = await open(page, "./");
  await expect(lamp(page)).toHaveAttribute("data-state", "live");
  const knob = instrument(page).getByRole("slider", { name: "Resistance" });
  await knob.press("ArrowRight");
  await expect(knob).not.toHaveAttribute("aria-valuetext", "39 Ω");
  await expect(lamp(page)).toHaveText(/in \d+ ms$/);
  await instrument(page).getByRole("radio", { name: "Oscillating" }).check();
  await expect(instrument(page).locator(".tube-legend")).toContainText("v(b2)");
  check();
});

test("the first view does not load the parts of the simulator", async ({ page }) => {
  const files: string[] = [];
  page.on("request", (request) => files.push(request.url()));
  await open(page, "./");
  await expect(lamp(page)).toHaveAttribute("data-state", "live");
  expect(files.filter((file) => /\/(simulator|editor|schematic|scope|workbench)-/.test(file))).toEqual([]);
});

test("without the WebAssembly file, recorded results stay and say so", async ({ page }) => {
  await page.route("**/*.wasm", (route) => route.abort());
  await page.goto("./");
  // The page tries again for some seconds first.
  await expect(lamp(page)).toHaveText(/^Recorded result: /, { timeout: 20_000 });
  await expect(instrument(page).locator(".tube-legend")).toContainText("v(out)");
});

test("a browser without WebAssembly shows recorded results, and its knobs are off", async ({ page }) => {
  await page.addInitScript("delete globalThis.WebAssembly");
  await page.goto("./");
  await expect(lamp(page)).toHaveText("Recorded result: this browser has no WebAssembly");
  await expect(instrument(page).getByRole("slider", { name: "Resistance" })).toBeDisabled();
});

test("without scripts the text is there", async ({ browser, baseURL }) => {
  const context = await browser.newContext({ javaScriptEnabled: false, ...(baseURL ? { baseURL } : {}) });
  const page = await context.newPage();
  await page.goto("./");
  await expect(page.getByRole("heading", { name: "Speed beside ngspice" })).toBeVisible();
  await expect(page.locator(".noscript")).toBeVisible();
  await context.close();
});

test("every example runs, and the whole page is accessible and fits", async ({ page }) => {
  test.slow();
  const check = await open(page, "./");
  await startAll(page);
  await expect(page.locator(".checks-found").last()).toHaveText("4.828 %");
  await expectGoodPage(page);
  check();
});

test("all ten analyses give a result", async ({ page }) => {
  const check = await open(page, "./");
  const demo = page.locator('[data-demo="analyses"]');
  await demo.scrollIntoViewIfNeeded();
  await expect(demo.locator(".push-button")).toHaveCount(10);
  for (const key of await demo.getByRole("radio").all()) {
    await key.check();
    await expect(demo.locator(".lamp")).toHaveAttribute("data-state", "live");
    await expect(demo.locator(".tube-legend, .tube-readings").first()).toBeAttached();
    expect(await demo.locator(".tube-legend li, .tube-readings tr").count()).toBeGreaterThan(1);
  }
  check();
});

test("the timer 555 follows its knobs and its formulas, by keyboard and as one pulse", async ({ page }) => {
  const check = await open(page, "./");
  const demo = page.locator('[data-demo="timer"]');
  await demo.scrollIntoViewIfNeeded();
  await expect(demo.locator(".lamp")).toHaveAttribute("data-state", "live");
  const row = (name: RegExp) => demo.getByRole("row", { name });
  await expect(row(/Frequency/)).toContainText("480.9 Hz479.8 Hz");
  await expect(row(/Duty cycle/)).toContainText("66.7 %66.6 %");
  // The supply is in no formula, and the capacitor is.
  await demo.getByRole("slider", { name: "Supply" }).press("End");
  await expect(demo.getByRole("slider", { name: "Supply" })).toHaveAttribute("aria-valuetext", "16 V");
  await demo.getByRole("slider", { name: "C", exact: true }).press("End");
  await expect(row(/Frequency/)).toContainText(/48\.09 Hz4[78]\.\d+ Hz/);
  await demo.getByRole("radio", { name: "One pulse" }).check();
  await expect(row(/Length of the pulse/)).toContainText(/1\.099 ms1\.\d+ ms/);
  await demo.getByRole("link", { name: "Open in the simulator" }).click();
  await expect(status(page)).toHaveText("Finished");
  check();
});

test("the op-amp 741 says what limits it", async ({ page }) => {
  const check = await open(page, "./");
  const demo = page.locator('[data-demo="opamp"]');
  await demo.scrollIntoViewIfNeeded();
  const remark = demo.locator(".chip-remark");
  await expect(demo.locator(".lamp")).toHaveAttribute("data-state", "live");
  await expect(remark).toContainText("The slew rate limits");
  await expect(demo.getByRole("row", { name: /Peak/ })).toContainText(/6\.25 V6\.\d+ V/);
  await demo.getByRole("slider", { name: "Input" }).press("Home");
  await expect(remark).toContainText("Nothing limits");
  await demo.getByRole("slider", { name: "Gain" }).press("End");
  await expect(remark).toContainText("The bandwidth limits");
  await demo.getByRole("slider", { name: "Input" }).press("End");
  await demo.getByRole("slider", { name: "Slew rate" }).press("End");
  await demo.getByRole("slider", { name: "Frequency" }).press("Home");
  await expect(remark).toContainText("The supply limits");
  await expect(demo.getByText("Live: simulated")).toBeVisible();
  check();
});

test("on a phone the screen and the knobs of a chip are in view together", async ({ page, isMobile }) => {
  test.skip(!isMobile, "about phones");
  await open(page, "./");
  const demo = page.locator('[data-demo="timer"]');
  await demo.scrollIntoViewIfNeeded();
  await expect(demo.locator(".lamp")).toHaveAttribute("data-state", "live");
  const screen = (await demo.locator(".tube").boundingBox())!;
  const knobs = (await demo.locator(".chip-knobs").boundingBox())!;
  expect(knobs.y + knobs.height - screen.y).toBeLessThan(page.viewportSize()!.height);
  expect(knobs.y).toBeGreaterThan(screen.y + screen.height);
});

test("an example opens in the simulator, and the way back leads to the page", async ({ page }) => {
  const check = await open(page, "./");
  await page.getByRole("link", { name: "Edit this circuit" }).click();
  await expect(status(page)).toHaveText("Finished");
  await show(page, "Netlist");
  await expect(page.locator(".cm-line").first()).toContainText("resonant circuit ring");
  await page.goBack();
  await expect(page.getByRole("heading", { name: "Ohmic", level: 1 })).toBeVisible();
  await expect(page.locator(".simulator")).toBeHidden();
  check();
});

test("an unknown address has a page of its own", async ({ page }) => {
  await page.goto("404.html");
  await expect(page.getByRole("link", { name: "Go to Ohmic" })).toHaveAttribute("href", "/ohmic/");
  await expect(page.getByRole("link", { name: "Open the simulator" })).toHaveAttribute("href", "/ohmic/#/simulator");
  await expectGoodPage(page);
});
