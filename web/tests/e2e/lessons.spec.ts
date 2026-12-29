/** Lessons that run: results without a click, sliders, steps, questions and drawings that move. */

import { expect, type Page, test } from "@playwright/test";
import { expectGoodPage, lamp, open, setNetlist } from "./helpers";

const FIRST = "docs/tutorial/first-circuit/";
const circuit = (page: Page, index = 0) => page.locator("[data-circuit]").nth(index);
const result = (page: Page, index = 0) => circuit(page, index).locator(".circuit-result");
const button = (page: Page, name: string, index = 0) => circuit(page, index).getByRole("button", { name, exact: true });
const see = (page: Page, index = 0) => circuit(page, index).locator("pre.deck").scrollIntoViewIfNeeded();

/** Keeps the simulator from arriving until the test lets it. */
async function hold(page: Page): Promise<() => void> {
  let release = () => {};
  const released = new Promise<void>((resolve) => (release = resolve));
  await page.route(/\.wasm$/, async (route) => {
    await released;
    await route.continue();
  });
  return release;
}

test("a lesson shows its results without a click, and is a good page then", async ({ page }) => {
  const check = await open(page, FIRST);
  await see(page);
  await expect(result(page).getByRole("row", { name: /v\(out\)/ })).toContainText("3.000 V");
  await expect(page.getByRole("button", { name: "Voltages and charges" })).toHaveAttribute("aria-pressed", "true");
  await page.getByText("Answer", { exact: true }).click();
  await expectGoodPage(page);
  check();
});

test("the guide loads the simulator only for a click, and so does a lesson that saves data", async ({ page }) => {
  await page.addInitScript(() => Object.defineProperty(navigator, "connection", { value: { saveData: true } }));
  const files: string[] = [];
  page.on("request", (request) => files.push(request.url()));
  for (const address of ["docs/guide/getting-started/", FIRST]) {
    await open(page, address);
    await see(page);
    // Whatever begins by itself begins when the browser has nothing else to do.
    await page.evaluate(() => new Promise((done) => requestIdleCallback(() => requestIdleCallback(done))));
    expect(files.filter((file) => /\.wasm|worker|tools/.test(file))).toEqual([]);
  }
  await button(page, "Run").click();
  await expect(result(page).getByRole("row", { name: /v\(out\)/ })).toContainText("3.000 V");
});

test("a step into a mistake shows what the test bench of the lesson says", async ({ page }) => {
  const check = await open(page, "docs/tutorial/test-benches/");
  const step = page.locator(".step").first();
  await step.getByRole("button").click();
  await expect(step).toContainText("a test has failed");
  await expect(step.locator(".step-errors")).toContainText("nobody held the button that long");
  await expectGoodPage(page);
  check();
});

for (const [name, address, count, found] of [
  ["timer 555", "docs/tutorial/verilog-ams/timer-555/", 4, /period\s*2\.084 m/],
  ["op-amp 741", "docs/tutorial/verilog-ams/opamp-741/", 3, /speed\s*494\.1 m/],
] as const) {
  test(`the lesson on the ${name} runs, with its sliders and its steps`, async ({ page }) => {
    test.slow();
    const check = await open(page, address);
    await expect(page.locator("[data-circuit]")).toHaveCount(count);
    for (let index = 0; index < count; index++) {
      await see(page, index);
      await expect(result(page, index).getByText("Finished")).toBeVisible();
    }
    await expect(result(page)).toContainText(found);
    const slider = circuit(page).getByRole("slider").first();
    await slider.press("End");
    await expect(result(page)).not.toContainText(found);
    const step = page.locator(".step").first();
    await step.getByRole("button").click();
    await expect(step.getByRole("button", { name: "Undo" })).toBeVisible();
    await expectGoodPage(page);
    check();
  });
}

test("Run pressed on several netlists runs them all, one after another", async ({ page }) => {
  const release = await hold(page);
  const check = await open(page, "docs/tutorial/rectifiers/");
  await button(page, "Run", 0).click();
  await button(page, "Run", 1).click();
  await expect(circuit(page, 1).getByText("Runs after the simulation before it.")).toBeVisible();
  release();
  for (const index of [0, 1]) await expect(result(page, index).getByText("Finished")).toBeVisible();
  await expect(page.getByText("Stopped")).toHaveCount(0);
  check();
});

test("Run while a netlist runs by itself does not stop it", async ({ page }) => {
  const release = await hold(page);
  const asked = page.waitForRequest(/\.wasm$/);
  await open(page, FIRST);
  await see(page);
  await asked;
  await button(page, "Run").click();
  await expect(button(page, "Stop")).toBeVisible();
  release();
  await expect(result(page).getByRole("row", { name: /v\(out\)/ })).toContainText("3.000 V");
  await expect(page.getByText("Stopped")).toHaveCount(0);
});

test("a slider moves the numbers, by keyboard, and the first curve stays", async ({ page }) => {
  const check = await open(page, "docs/tutorial/rc-and-rlc/");
  await see(page);
  const row = result(page).getByRole("row", { name: /one/ });
  await expect(row).toContainText("3.160");
  const slider = result(page).getByRole("slider", { name: /^R1/ });
  await expect(slider).toHaveAttribute("aria-valuetext", /1 kΩ/);
  await slider.focus();
  await page.keyboard.press("Home");
  await expect(row).toContainText("5.000");
  await expect(circuit(page).locator(".deck-new")).toContainText("R1 in  out 100");
  await expect(result(page).getByText("Thin lines")).toBeVisible();
  await expectGoodPage(page);
  await button(page, "Undo changes").click();
  await expect(row).toContainText("3.160");
  await expect(result(page).getByText("Thin lines")).toBeHidden();
  check();
});

test("a netlist that fails on purpose shows its error again after a step", async ({ page }) => {
  const check = await open(page, "docs/tutorial/trouble/");
  await see(page);
  await expect(result(page).getByText("The netlist cannot run")).toBeVisible();
  const step = page.locator(".step").first();
  await step.getByRole("button").click();
  await expect(step.getByText("Finished")).toBeVisible();
  await expect(result(page).getByText("Finished")).toBeVisible();
  await step.getByRole("button", { name: "Undo" }).click();
  await expect(result(page).getByText("The netlist cannot run")).toBeVisible();
  await expect(result(page).getByText("Finished")).toHaveCount(0);
  check();
});

test("a step makes its change, shows what is different, and is undone", async ({ page }) => {
  const check = await open(page, FIRST);
  const step = page.locator(".step", { has: page.getByRole("button", { name: "Try R2 out 0 2k" }) });
  await page.getByRole("button", { name: "Try R2 out 0 2k" }).click();
  const open_ = page.locator(".step", { hasText: "Undo" });
  await expect(open_.locator("ins")).toHaveText("+ R2 out 0 2k");
  await expect(open_.getByRole("row", { name: /v\(out\)/ })).toHaveText(/3\.000 V\s*4\.500 V/);
  await expect(circuit(page).locator(".deck-new")).toHaveText("R2 out 0 2k");
  await expectGoodPage(page);
  await open_.getByRole("button", { name: "Undo" }).click();
  await expect(step).toBeVisible();
  await expect(circuit(page).locator("pre")).toContainText("R2 out 0   1k");
  await expect(result(page).getByRole("row", { name: /v\(out\)/ })).toContainText("3.000 V");
  check();
});

test("large text fits a phone, also with an open step", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 800 });
  await open(page, "docs/tutorial/mosfets/");
  await page.addStyleTag({ content: "html { font-size: 200% !important; }" });
  const step = page.locator(".step").first();
  await step.getByRole("button").click();
  await expect(step.locator(".step-numbers, canvas").first()).toBeVisible();
  await see(page, 1);
  await expect(page.locator(".live-controls").first()).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
});

test("large text leaves room for the results that come by themselves", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 800 });
  await open(page, "docs/tutorial/digital/");
  await page.addStyleTag({ content: "html { font-size: 200% !important; }" });
  await page.getByText("Answer", { exact: true }).click();
  for (let index = 0; index < (await page.locator("[data-circuit]").count()); index++) {
    await see(page, index);
    await expect(result(page, index).getByRole("button", { name: "Save as CSV" })).toBeVisible();
  }
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
});

test("a long step on a phone breaks its code and not its words", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await open(page, "docs/tutorial/time/");
  const step = page.getByRole("button", { name: "Try V2 wave 0 pwl(0 0 2m 3 6m 3 7m -1)" });
  await expect(step).toBeVisible();
  const lines = await step.evaluate((button) => {
    const word = document.createRange();
    word.setStart(button.firstChild!.firstChild ?? button.firstChild!, 0);
    word.setEnd(button.firstChild!.firstChild ?? button.firstChild!, 3);
    return word.getClientRects().length;
  });
  expect(lines).toBe(1);
});

test("an answer is held against the simulation", async ({ page }) => {
  const check = await open(page, FIRST);
  const field = page.getByRole("textbox", { name: "v(out) in V" });
  const verdict = page.locator(".ask-verdict");
  await field.fill("3");
  await field.press("Enter");
  await expect(verdict).toHaveText("3.000 V does not fit. The right answer is smaller.");
  await field.fill("2250 mV");
  await field.press("Enter");
  await expect(verdict).toHaveText("Right. The simulation gives 2.250 V.");
  await expectGoodPage(page);
  check();
});

test("charges stand still for whoever wants less motion, and the drawing can be plain", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await open(page, "docs/tutorial/rc-and-rlc/");
  await see(page);
  const controls = page.getByRole("group", { name: "Drawing" }).first();
  const toggle = controls.getByRole("button", { name: "Voltages and charges" });
  await expect(toggle).toHaveAttribute("aria-pressed", "false");
  await toggle.click();
  await expect(controls.getByRole("button", { name: "Play" })).toBeVisible();
  const plates = page.locator(".live-sheet").first().locator(".live-plates g:not([hidden])");
  await expect(plates.first()).toBeVisible();
  await toggle.click();
  await expect(plates).toHaveCount(0);
  await expect(page.locator(".live-sheet canvas").first()).toBeHidden();
});

test("a drawing without voltages to show stays as it is", async ({ page }) => {
  await open(page, "docs/tutorial/frequency/");
  await see(page);
  await expect(result(page).getByText("Finished")).toBeVisible();
  await expect(page.getByRole("group", { name: "Drawing" })).toHaveCount(0);
});

test("a broken download of the simulator is tried again by itself", async ({ page }) => {
  let broken = 0;
  await page.route(/\.wasm$/, (route) => (broken++ < 2 ? route.abort("connectionreset") : route.continue()));
  await page.goto(FIRST);
  await see(page);
  await expect(result(page).getByRole("row", { name: /v\(out\)/ })).toContainText("3.000 V", { timeout: 20_000 });
  expect(broken).toBe(3);
});

test("a simulator that does not arrive says so, and Run tries again", async ({ page }) => {
  test.setTimeout(60_000);
  await page.route(/\.wasm$/, (route) => route.abort("connectionreset"));
  await page.goto(FIRST);
  await see(page);
  await expect(circuit(page)).toContainText("The simulator could not be downloaded. Check the connection", { timeout: 30_000 });
  await page.unroute(/\.wasm$/);
  await button(page, "Run").click();
  await expect(result(page).getByRole("row", { name: /v\(out\)/ })).toContainText("3.000 V");
});

test("the simulator page tries again, too", async ({ page }) => {
  let broken = 0;
  await page.route(/\.wasm$/, (route) => (broken++ < 2 ? route.abort("connectionreset") : route.continue()));
  await page.goto("./#/simulator");
  await expect(lamp(page)).toHaveText(/^Finished in/, { timeout: 20_000 });
});

test("a click on Run right after a change does not stop what began by itself", async ({ page }) => {
  const check = await open(page);
  await expect(lamp(page)).toHaveText(/^Finished in/);
  // Some seconds, so that it still runs when the click comes.
  await setNetlist(page, "Slow\nV1 a 0 sin(0 1 1k)\nR1 a b 1k\nC1 b 0 1n\n.tran 1u 400m 0 0.1u\n.print tran v(b)\n.end\n");
  const box = (await page.getByRole("button", { name: "Run the circuit" }).boundingBox())!;
  await expect(lamp(page)).toHaveText(/^Running/);
  // Where somebody aims who saw Run there.
  await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2);
  await expect(lamp(page)).toHaveText(/^Finished in/, { timeout: 60_000 });
  check();
});
