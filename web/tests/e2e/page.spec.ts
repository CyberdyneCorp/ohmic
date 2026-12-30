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

test("the converter finds its code, and loses bits to its weights and its switch", async ({ page }) => {
  test.slow();
  const check = await open(page, "./");
  const demo = page.locator('[data-demo="converter"]');
  const lamp = demo.locator(".lamp");
  const row = (name: RegExp) => demo.getByRole("row", { name });
  const knob = (name: string) => demo.getByRole("slider", { name });
  await demo.scrollIntoViewIfNeeded();
  await expect(lamp).toHaveAttribute("data-state", "live");
  await knob("Mismatch").press("Home");
  await knob("Input").press("Home");
  await expect(row(/^Code/)).toContainText("rounded down00");
  // Slow views wait for the end of a turn. A press of a key is a whole turn.
  await demo.getByRole("radio", { name: "Staircase" }).check();
  await knob("Mismatch").press("Home");
  await expect(row(/Width of code 511/)).toContainText(/1\.00 LSB(0\.99|1\.\d+) LSB/);
  await demo.getByRole("radio", { name: "Spectrum" }).check();
  await expect(row(/Effective number/)).toContainText(/9\.97(9\.[89]|10\.)\d+/);
  await knob("Frequency").press("End");
  await knob("R open").press("Home");
  await expect(demo.locator(".chip-remark")).toContainText("The open switch leaks");
  await expect(row(/Effective number/)).toContainText(/9\.97[1-6]\.\d+/);
  await expect(lamp).toHaveAttribute("data-state", "live");
  await demo.getByRole("link", { name: "Open in the simulator" }).click();
  await expect(status(page)).toHaveText("Finished");
  check();
});

test("the PLL locks when its formulas say so, and rings with little resistance", async ({ page }) => {
  test.slow();
  const check = await open(page, "./");
  const demo = page.locator('[data-demo="pll"]');
  const lamp = demo.locator(".lamp");
  const row = (name: RegExp) => demo.getByRole("row", { name });
  const knob = (name: string) => demo.getByRole("slider", { name, exact: true });
  await demo.scrollIntoViewIfNeeded();
  await expect(lamp).toHaveAttribute("data-state", "live");
  await expect(row(/^Output frequency/)).toContainText(/4\.080 MHz4\.080 MHz/);
  await expect(row(/^Damping/)).toContainText(/0\.560\.5\d/);
  await knob("Divider").press("Home");
  await expect(row(/^Output frequency/)).toContainText(/2\.040 MHz2\.040 MHz/);
  await knob("Divider").press("End");
  await knob("R").press("Home");
  await knob("Current").press("Home");
  await expect(demo.locator(".chip-remark")).toContainText("Little damping");
  await expect(row(/^Time to lock/)).toContainText(/\d+ µs\d+ µs/);
  await expect(lamp).toHaveAttribute("data-state", "live");
  await demo.getByRole("link", { name: "Open in the simulator" }).click();
  await expect(status(page)).toHaveText("Finished");
  check();
});

test("the buck converter follows its load, and swings without a derivative part", async ({ page }) => {
  test.slow();
  const check = await open(page, "./");
  const demo = page.locator('[data-demo="buck"]');
  const lamp = demo.locator(".lamp");
  const row = (name: RegExp) => demo.getByRole("row", { name });
  const knob = (name: string) => demo.getByRole("slider", { name, exact: true });
  const remark = demo.locator(".chip-remark");
  await demo.scrollIntoViewIfNeeded();
  await expect(lamp).toHaveAttribute("data-state", "live");
  await expect(row(/^Phase margin/)).toContainText(/68\.9°68\.\d°/);
  await expect(row(/^Ripple of the output/)).toContainText(/11\.1 mV1\d\.\d mV/);
  await expect(remark).toContainText("comes to rest");
  // Each press of a key is a whole turn, and simulates.
  await knob("KD").press("Home");
  await expect(remark).toContainText(/below zero.*The output goes from −\d/);
  await expect(row(/^Phase margin/)).toContainText("−31.0°−31.0°");
  // The averaged view keeps the values, and follows at once.
  await demo.getByRole("radio", { name: "Loop, averaged" }).check();
  await expect(remark).toContainText(/^Averaged: .*below zero/);
  await expect(knob("KD")).toHaveAttribute("aria-valuetext", "0");
  await knob("KD").press("End");
  await expect(row(/^Phase margin/)).not.toContainText("−");
  await demo.getByRole("radio", { name: "One period" }).check();
  await expect(demo.locator(".tube-legend")).toContainText(/hs\s*ls\s*inductor/);
  await knob("Dead time").press("Home");
  await expect(remark).toContainText("No dead time");
  await expect(lamp).toHaveAttribute("data-state", "live");
  await demo.getByRole("link", { name: "Open in the simulator" }).click();
  await expect(status(page)).toHaveText("Finished");
  check();
});

test("a slow view waits until its knob is let go", async ({ page, isMobile }) => {
  test.skip(isMobile, "turns the knob with a mouse");
  const check = await open(page, "./");
  const demo = page.locator('[data-demo="converter"]');
  const lamp = demo.locator(".lamp");
  await demo.scrollIntoViewIfNeeded();
  await demo.getByRole("radio", { name: "Spectrum" }).check();
  await expect(lamp).toHaveAttribute("data-state", "live");
  const dial = demo.locator(".knob-dial").nth(1);
  await dial.scrollIntoViewIfNeeded();
  const { x, y, width, height } = (await dial.boundingBox())!;
  await page.mouse.move(x + width / 2, y + height / 2);
  await page.mouse.down();
  await page.mouse.move(x + width / 2 + 40, y + height / 2, { steps: 5 });
  await expect(lamp).toHaveText("Let go of the knob to simulate");
  await page.mouse.up();
  await expect(lamp).toHaveText(/in \d+ ms$/);
  check();
});

for (const chip of ["timer", "converter", "buck"]) {
  test(`on a phone the screen and the knobs of the ${chip} are in view together`, async ({ page, isMobile }) => {
    test.skip(!isMobile, "about phones");
    await open(page, "./");
    const demo = page.locator(`[data-demo="${chip}"]`);
    await demo.scrollIntoViewIfNeeded();
    await expect(demo.locator(".lamp")).toHaveAttribute("data-state", "live");
    const screen = (await demo.locator(".tube").boundingBox())!;
    const knobs = (await demo.locator(".chip-knobs").boundingBox())!;
    expect(knobs.y + knobs.height - screen.y).toBeLessThan(page.viewportSize()!.height);
    expect(knobs.y).toBeGreaterThan(screen.y + screen.height);
  });
}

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
