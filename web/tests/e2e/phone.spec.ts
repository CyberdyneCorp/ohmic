/** The simulator on a phone: the waveform and the drawing have most of the screen. */

import { expect, type Locator, type Page, test } from "@playwright/test";
import { expectGoodPage, lamp, netlist, open, runWritten, scope, show, write } from "./helpers";

test.skip(({ isMobile }) => !isMobile, "about phones");

const sheet = (page: Page) => page.getByRole("application", { name: "Drawing" });
const bin = (page: Page) => page.getByRole("toolbar", { name: "Parts" });
const more = (page: Page) => page.getByRole("button", { name: "More" });

async function boxOf(locator: Locator) {
  const box = await locator.boundingBox();
  if (!box) throw new Error("not visible");
  return { ...box, right: box.x + box.width, bottom: box.y + box.height };
}

const isWiderThanWindow = (page: Page) =>
  page.evaluate(() => [...document.querySelectorAll("html, .simulator, .panes")].some((one) => one.scrollWidth > innerWidth + 1));

test("waveform and drawing have most of the first screen", async ({ page }) => {
  const check = await open(page);
  await expect(lamp(page)).toHaveText(/^Finished in/);
  const { height } = page.viewportSize()!;
  await show(page, "Oscilloscope");
  const screen = await boxOf(page.locator(".scope-screen"));
  expect(screen.y).toBeLessThan(0.3 * height);
  expect(screen.height).toBeGreaterThan(0.6 * height);
  expect(screen.bottom).toBeLessThan(height);
  await show(page, "Schematic");
  const drawing = await boxOf(page.locator(".sch-sheet"));
  expect(drawing.y).toBeLessThan(0.38 * height);
  expect(drawing.height).toBeGreaterThan(0.5 * height);
  expect(drawing.bottom).toBeLessThan(height);
  await expectGoodPage(page);
  check();
});

test("a phone on its side shows the waveform and the drawing", async ({ page }) => {
  await page.setViewportSize({ width: 750, height: 342 });
  const check = await open(page);
  await expect(lamp(page)).toHaveText(/^Finished in/);
  await show(page, "Oscilloscope");
  const screen = await boxOf(page.locator(".scope-screen"));
  expect(screen.y).toBeLessThan(140);
  expect(screen.height).toBeGreaterThan(190);
  await show(page, "Schematic");
  const drawing = await boxOf(page.locator(".sch-sheet"));
  expect(drawing.y).toBeLessThan(140);
  expect(drawing.bottom).toBeLessThanOrEqual(342);
  expect(await isWiderThanWindow(page)).toBe(false);
  await expectGoodPage(page);
  check();
});

test("the other commands are behind one button", async ({ page }) => {
  const check = await open(page);
  const link = page.getByRole("button", { name: "Copy link" });
  await expect(link).toBeHidden();
  await more(page).tap();
  await expect(more(page)).toHaveAttribute("aria-expanded", "true");
  await expect(page.locator(".tools").getByRole("link", { name: "Docs" })).toBeVisible();
  await expect(page.locator(".tools").getByRole("link", { name: "Start page" })).toBeVisible();
  await expectGoodPage(page);
  // A switch leaves the menu open.
  await page.getByRole("checkbox", { name: "Run after changes" }).uncheck();
  await expect(link).toBeVisible();
  await link.focus();
  await page.keyboard.press("Escape");
  await expect(link).toBeHidden();
  await expect(more(page)).toBeFocused();
  await more(page).tap();
  await page.getByRole("tab", { name: "Netlist" }).tap();
  await expect(link).toBeHidden();
  check();
});

test("all parts open from the bin, and one goes to the sheet", async ({ page }) => {
  const check = await open(page);
  await show(page, "Schematic");
  const all = page.getByRole("button", { name: "All parts" });
  await all.tap();
  await expect(all).toHaveAttribute("aria-expanded", "true");
  await expectGoodPage(page);
  await bin(page).getByRole("button", { name: "Inductor", exact: true }).tap();
  await expect(all).toHaveAttribute("aria-expanded", "false");
  const box = await boxOf(sheet(page));
  await page.touchscreen.tap(box.x + 60, box.y + 60);
  expect(await netlist(page)).toMatch(/^L1 /m);
  check();
});

test("a finger along the bin moves the row and takes no part", async ({ page }) => {
  await open(page);
  await show(page, "Schematic");
  const from = await boxOf(bin(page).getByRole("button", { name: "Resistor", exact: true }));
  const [x, y] = [from.x + 20, from.y + 20];
  const session = await page.context().newCDPSession(page);
  const touch = (type: "touchStart" | "touchMove" | "touchEnd", at?: number) =>
    session.send("Input.dispatchTouchEvent", { type, touchPoints: at === undefined ? [] : [{ x: at, y }] });
  await touch("touchStart", x);
  for (let step = 1; step <= 8; step++) await touch("touchMove", x - 20 * step);
  await touch("touchEnd");
  await expect.poll(() => bin(page).evaluate((row) => row.scrollLeft)).toBeGreaterThan(50);
  await expect(sheet(page)).not.toHaveAttribute("data-tool", "place");
});

test("every control has room for a finger", async ({ page }) => {
  await open(page);
  await expect(lamp(page)).toHaveText(/^Finished in/);
  for (const name of ["Schematic", "Netlist", "Oscilloscope", "Results"] as const) {
    await show(page, name);
    const small = await page.locator(".simulator").evaluate((view) =>
      [...view.querySelectorAll("button, select, input, textarea, a.button")]
        .filter((one) => one.checkVisibility() && !one.closest(".skip"))
        .map((one) => ({ name: one.getAttribute("aria-label") ?? one.textContent, box: (one.closest("label.tools-live") ?? one).getBoundingClientRect() }))
        .filter(({ box }) => box.width < 43.5 || box.height < 43.5)
        .map(({ name, box }) => `${name}: ${box.width} by ${box.height}`),
    );
    expect(small, name).toEqual([]);
  }
});

test("a slider works while the waveform is visible", async ({ page }) => {
  const check = await open(page);
  await expect(lamp(page)).toHaveText(/^Finished in/);
  await show(page, "Schematic");
  await sheet(page).focus();
  const button = page.getByRole("button", { name: "Slider for Capacitance" });
  for (let step = 0; step < 12 && !(await button.isVisible()); step++) {
    await page.keyboard.press(".");
    await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
  }
  await button.tap();
  await show(page, "Oscilloscope");
  const range = page.getByRole("slider", { name: "C1, Capacitance" });
  const [screen, track] = [await boxOf(page.locator(".scope-screen")), await boxOf(range)];
  expect(screen.height).toBeGreaterThan(300);
  expect(screen.bottom).toBeLessThan(track.y);
  expect(track.bottom).toBeLessThanOrEqual(page.viewportSize()!.height);
  await page.touchscreen.tap(track.right - 12, track.y + track.height / 2);
  await expect(range).not.toHaveAttribute("aria-valuetext", "470 nF");
  await expect(scope(page)).toBeVisible();
  // Also with the phone on its side.
  await page.setViewportSize({ width: 750, height: 342 });
  await expect
    .poll(async () => (await boxOf(page.locator(".scope-screen"))).bottom - (await boxOf(range)).y)
    .toBeLessThanOrEqual(0);
  expect((await boxOf(page.locator(".scope-screen"))).height).toBeGreaterThan(130);
  check();
});

test("text of twice the size keeps everything in reach", async ({ page }) => {
  await open(page);
  await page.addStyleTag({ content: "html { font-size: 200% }" });
  for (const name of ["Schematic", "Netlist", "Oscilloscope", "Results"] as const) {
    const tab = page.getByRole("tab", { name });
    await tab.tap();
    await expect(tab).toBeInViewport({ ratio: 0.9 });
    expect(await isWiderThanWindow(page), name).toBe(false);
  }
  await more(page).tap();
  const menu = await boxOf(page.locator(".tools-menu"));
  expect(menu.x).toBeGreaterThanOrEqual(0);
  expect(menu.right).toBeLessThanOrEqual(page.viewportSize()!.width);
});

test("a result that comes late does not lead away from what somebody does", async ({ page }) => {
  let release = () => {};
  const released = new Promise<void>((resolve) => (release = resolve));
  await page.route(/\.wasm$/, async (route) => {
    await released;
    await route.continue();
  });
  // Numbers only, for which the page would turn to the results.
  const text = "Divider\nV1 in 0 10\nR1 in out 1k\nR2 out 0 1k\n.op\n.end\n";
  await page.goto("./#/simulator");
  // The first circuit brings its own pane to the front when it opens.
  await expect(page.locator(".sch-part").first()).toBeAttached();
  await page.getByRole("tab", { name: "Netlist", exact: true }).click();
  await write(page, text);
  await runWritten(page);
  await page.getByRole("tab", { name: "Netlist", exact: true }).click();
  await page.getByRole("button", { name: "File", exact: true }).click();
  release();
  await expect(lamp(page)).toHaveText(/^Finished in/);
  await expect(page.getByRole("menuitem", { name: /^Save/ }).first()).toBeVisible();
});
