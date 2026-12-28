/** Charges that move along the wires, and the bar that leads them through time. */

import { expect, type Page, test } from "@playwright/test";
import { expectGoodPage, lamp, open, openExample, run, setNetlist, show } from "./helpers";

const sheet = (page: Page) => page.getByRole("application", { name: "Drawing" });
const toggle = (page: Page) => page.getByRole("button", { name: "Show currents" });
const bar = (page: Page) => page.getByRole("group", { name: "Moving charges" });
const slider = (page: Page) => bar(page).getByRole("slider");
const time = async (page: Page) => Number(await slider(page).inputValue());

/** How many pixels of the picture are painted. */
const painted = (page: Page) =>
  page.locator(".sch-flow").evaluate((element) => {
    const canvas = element as HTMLCanvasElement;
    if (canvas.hidden || canvas.width === 0) return 0;
    const { data } = canvas.getContext("2d")!.getImageData(0, 0, canvas.width, canvas.height);
    let count = 0;
    for (let at = 3; at < data.length; at += 4) if (data[at]! > 0) count++;
    return count;
  });

async function ready(page: Page): Promise<() => void> {
  const expectNoProblems = await open(page);
  await show(page, "Schematic");
  await expect(lamp(page)).toHaveText(/^Finished in/);
  return expectNoProblems;
}

/** Presses the button. If the first run was slow, the page asks for Run instead of running again. */
async function turnOn(page: Page): Promise<void> {
  await toggle(page).click();
  const waits = bar(page).getByText("Run the circuit to see them");
  await expect.poll(async () => (await waits.isVisible()) || (await painted(page)) > 500).toBe(true);
  if (await waits.isVisible()) await page.keyboard.press("ControlOrMeta+Enter");
}

test("charges move after a run, and can be led through time", async ({ page }) => {
  const expectNoProblems = await ready(page);
  await expect(toggle(page)).toHaveAttribute("aria-pressed", "true");
  await expect.poll(() => time(page)).toBeGreaterThan(10);
  expect(await painted(page)).toBeGreaterThan(500);
  await bar(page).getByRole("button", { name: "Pause" }).click();
  const still = await time(page);
  await page.waitForTimeout(300);
  expect(await time(page)).toBe(still);
  // 1 ms is a thousandth of 8 ms times 125.
  await slider(page).fill("125");
  await expect(bar(page)).toContainText("1.00 ms");
  // After two time constants, 0.88 of 5 V.
  await expect(sheet(page).locator('[data-signal="v(out)"]')).toHaveText(/^4\.[34]\d V$/);
  await slider(page).press("ArrowRight");
  expect(await time(page)).toBe(126);
  await expectGoodPage(page);
  expectNoProblems();
});

test("the key and the button turn them off, and the browser remembers it", async ({ page }) => {
  await ready(page);
  await sheet(page).focus();
  await page.keyboard.press("c");
  await expect(toggle(page)).toHaveAttribute("aria-pressed", "false");
  await expect(bar(page)).toBeHidden();
  expect(await painted(page)).toBe(0);
  await page.reload();
  await run(page);
  await expect(lamp(page)).toHaveText(/^Finished in/);
  await show(page, "Schematic");
  await expect(toggle(page)).toHaveAttribute("aria-pressed", "false");
  // The result has no currents then, so the circuit runs once more.
  await turnOn(page);
  await expect.poll(() => time(page)).toBeGreaterThan(5);
});

test("they rest for people who want less motion", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await ready(page);
  await expect(toggle(page)).toHaveAttribute("aria-pressed", "false");
  await turnOn(page);
  await expect.poll(() => painted(page)).toBeGreaterThan(500);
  await expect(bar(page).getByRole("button", { name: "Play" })).toBeVisible();
  expect(await time(page)).toBe(0);
});

test("without a transient analysis the page says what is missing", async ({ page }) => {
  await ready(page);
  const analyses = page.getByRole("textbox", { name: "Analyses and other statements" });
  await analyses.fill(".ac dec 10 1 1meg");
  await run(page);
  await show(page, "Schematic");
  await expect(bar(page)).toContainText(".ac has no currents to show");
  await analyses.fill(".op");
  await run(page);
  await show(page, "Schematic");
  await expect(sheet(page)).toContainText("Operating point");
  await expect(slider(page)).toBeHidden();
});

test("a netlist by hand ends them", async ({ page }) => {
  await ready(page);
  await setNetlist(page, "Divider\nV1 a 0 5\nR1 a 0 1k\n.tran 1u 1m\n");
  await show(page, "Schematic");
  await expect(bar(page)).toContainText("does not come from this drawing");
  await expect.poll(() => painted(page)).toBe(0);
});

test("the picture stays on the wires while the sheet moves", async ({ page, isMobile }) => {
  test.skip(isMobile, "it has no wheel");
  await ready(page);
  await bar(page).getByRole("button", { name: "Pause" }).click();
  const box = (await sheet(page).boundingBox())!;
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.mouse.wheel(0, -240);
  const wrong = await page.evaluate(() => {
    const canvas = document.querySelector<HTMLCanvasElement>(".sch-flow")!;
    const place = canvas.getBoundingClientRect();
    const ratio = canvas.width / place.width;
    const context = canvas.getContext("2d")!;
    let misses = 0;
    for (const wire of document.querySelectorAll<SVGLineElement>(".sch-canvas .sch-wire")) {
      const { left, right, top, bottom } = wire.getBoundingClientRect();
      const [x, y] = [(left + right) / 2 - place.left, (top + bottom) / 2 - place.top];
      if (x < 0 || y < 0 || x > place.width || y > place.height) continue;
      if (context.getImageData(Math.round(x * ratio), Math.round(y * ratio), 1, 1).data[3] === 0) misses++;
    }
    return misses;
  });
  expect(wrong).toBe(0);
});

test("nothing moves over a part that is being dragged", async ({ page, isMobile }) => {
  test.skip(isMobile, "it has no mouse");
  await ready(page);
  await expect.poll(() => painted(page)).toBeGreaterThan(500);
  // The symbol alone: the middle of a part with its words can be empty.
  const box = (await page.locator(".sch-part").nth(1).locator("g").first().boundingBox())!;
  const [x, y] = [box.x + box.width / 2, box.y + box.height / 2];
  await page.mouse.move(x, y);
  await page.mouse.down();
  await page.mouse.move(x, y + 60, { steps: 5 });
  await expect.poll(() => painted(page)).toBe(0);
  // A line without height never counts as visible.
  await expect(sheet(page).locator(".sch-wire").first()).toHaveCSS("visibility", "visible");
  await page.mouse.up();
  await expect.poll(() => painted(page)).toBeGreaterThan(500);
});

test("the oscilloscope marks the time", async ({ page, isMobile }) => {
  test.skip(isMobile, "a phone shows one part at a time");
  await ready(page);
  await openExample(page, "Bridge rectifier");
  await expect(lamp(page)).toHaveText(/^Finished in/);
  await expect(page.locator(".scope-now")).toBeVisible();
  await toggle(page).click();
  await expect(page.locator(".scope-now")).toBeHidden();
});
