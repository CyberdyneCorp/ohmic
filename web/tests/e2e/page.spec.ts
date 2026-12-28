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
