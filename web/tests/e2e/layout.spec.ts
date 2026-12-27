/** What is visible without scrolling, what covers what, and the way of the keyboard. */

import { expect, type Locator, type Page, test } from "@playwright/test";
import { lamp, open, runWritten, setNetlist, show } from "./helpers";

const sheet = (page: Page) => page.getByRole("application", { name: "Drawing" });
const pane = (page: Page, name: string) => page.locator(`#pane-${name}`);

async function boxOf(locator: Locator) {
  const box = await locator.boundingBox();
  if (!box) throw new Error("it is not visible");
  return { ...box, right: box.x + box.width, bottom: box.y + box.height };
}

/** Whether a pane shows all of something without scrolling. */
async function expectInside(inner: Locator, outer: Locator): Promise<void> {
  const [part, room] = [await boxOf(inner), await boxOf(outer)];
  expect(part.y).toBeGreaterThanOrEqual(room.y);
  expect(part.bottom).toBeLessThanOrEqual(room.bottom);
  expect(part.x).toBeGreaterThanOrEqual(room.x);
  expect(part.right).toBeLessThanOrEqual(room.right);
}

test("every part of the bin is visible at once", async ({ page, isMobile }) => {
  if (!isMobile) await page.setViewportSize({ width: 1024, height: 768 });
  await open(page);
  await show(page, "Schematic");
  const bin = page.getByRole("toolbar", { name: "Parts" });
  if (isMobile) await page.getByRole("button", { name: "All parts" }).click();
  const parts = await bin.getByRole("button").all();
  expect(parts).toHaveLength(34);
  for (const part of parts) await expectInside(part, bin);
});

test("the hint stands below the sheet and covers nothing", async ({ page }) => {
  await open(page);
  await show(page, "Schematic");
  const [canvas, hint] = [await boxOf(sheet(page)), await boxOf(page.locator(".sch-hint"))];
  expect(hint.y).toBeGreaterThanOrEqual(canvas.bottom);
});

test("the ring around a field at the edge is not cut off", async ({ page }) => {
  await open(page);
  await show(page, "Schematic");
  await sheet(page).focus();
  await page.keyboard.press(".");
  const form = await boxOf(page.locator(".sch-inspector"));
  const field = await boxOf(page.locator(".sch-field .field").first());
  expect(field.x - form.x).toBeGreaterThanOrEqual(5);
  for (const one of await page.locator(".sch-field .field").all()) {
    expect(form.right - (await boxOf(one)).right).toBeGreaterThanOrEqual(5);
  }
});

for (const [width, height] of [
  [1440, 900],
  [1366, 640],
] as const) {
  test(`the controls of the oscilloscope are visible at ${width} by ${height}`, async ({ page, isMobile }) => {
    test.skip(isMobile, "a phone shows one part at a time and scrolls");
    await page.setViewportSize({ width, height });
    await open(page);
    await expect(lamp(page)).toHaveText(/^Finished in/);
    const controls = pane(page, "scope").locator(".scope-channel, .scope-group");
    await expect(controls).toHaveCount(4 + 2);
    // The last two hold the choice of more channels and the bits of a bus, and may be below.
    for (const control of (await controls.all()).slice(0, 4)) {
      await expectInside(control, pane(page, "scope"));
    }
  });
}

test("values without waveforms open the results where they were folded", async ({ page, isMobile }) => {
  if (!isMobile) await page.setViewportSize({ width: 1366, height: 640 });
  await open(page);
  await setNetlist(page, "Divider\nV1 a 0 5\nR1 a b 1k\nR2 b 0 1k\n.op\n");
  await runWritten(page);
  await expect(pane(page, "readings").getByRole("region", { name: "Operating point" })).toBeVisible();
  await expect(pane(page, "scope").getByRole("table")).toHaveCount(0);
});

test("a few keys lead to the drawing", async ({ page, isMobile }) => {
  test.skip(isMobile, "a phone has none");
  await open(page);
  await expect(lamp(page)).toHaveText(/^Finished in/);
  await page.keyboard.press("Tab");
  await expect(page.getByRole("button", { name: "Skip to the circuit" })).toBeFocused();
  let presses = 1;
  for (; presses < 41; presses++) {
    if (await sheet(page).evaluate((element) => element === document.activeElement)) break;
    await page.keyboard.press("Tab");
  }
  expect(presses).toBeLessThanOrEqual(12);
  await page.getByRole("button", { name: "Skip to the circuit" }).focus();
  await page.keyboard.press("Enter");
  await expect(sheet(page)).toBeFocused();
});

test("the page has a way past its links", async ({ page, isMobile }) => {
  test.skip(isMobile, "a phone has no keys");
  await open(page, "./");
  await page.keyboard.press("Tab");
  const skip = page.getByRole("link", { name: "Skip to the content" });
  await expect(skip).toBeFocused();
  await expect(skip).toBeVisible();
  await page.keyboard.press("Enter");
  await expect(page.locator("#page")).toBeFocused();
});

test("the tube fills its side of the panel", async ({ page, isMobile }) => {
  test.skip(isMobile, "a phone has one column");
  await page.setViewportSize({ width: 1024, height: 768 });
  await open(page, "./");
  const [tube, front] = [
    await boxOf(page.locator(".instrument .tube")),
    await boxOf(page.locator(".instrument-front")),
  ];
  expect(front.bottom - tube.bottom).toBeLessThan(60);
});

test("the values at the divisions are drawn above the traces", async ({ page }) => {
  await open(page, "./");
  const demo = page.locator('[data-demo="curves"]');
  await demo.scrollIntoViewIfNeeded();
  await expect(demo.locator(".lamp")).toHaveAttribute("data-state", "live");
  const painted = await demo.locator(".tube-drawing canvas").evaluateAll((canvases) =>
    canvases.map((canvas) => {
      const { width, height } = canvas as HTMLCanvasElement;
      const pixels = (canvas as HTMLCanvasElement).getContext("2d")?.getImageData(0, 0, width / 8, height);
      return pixels?.data.some((value) => value > 0) ?? false;
    }),
  );
  expect(painted.at(-1)).toBe(true);
  expect(await demo.locator(".tube-drawing canvas").last().getAttribute("class")).not.toBe("tube-traces");
});

test("the names of the analyses have room in their buttons", async ({ page }) => {
  await open(page, "./");
  // The buttons are made when the reader comes near.
  await page.locator('[data-demo="analyses"]').scrollIntoViewIfNeeded();
  const spans = page.locator(".analyses-choice .push-button span");
  await expect(spans).toHaveCount(10);
  const gaps = await spans.evaluateAll((elements) =>
    elements.map((element) => {
      const range = document.createRange();
      range.selectNodeContents(element);
      return (element.getBoundingClientRect().width - range.getBoundingClientRect().width) / 2;
    }),
  );
  expect(Math.min(...gaps)).toBeGreaterThanOrEqual(5);
});

test("a narrow window leaves room to search the examples", async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 780 });
  await open(page);
  await page.locator(".tools").getByRole("button", { name: "Examples" }).click();
  const dialog = page.getByRole("dialog", { name: "Examples" });
  const field = await boxOf(dialog.getByRole("searchbox", { name: "Search the examples" }));
  expect(field.width).toBeGreaterThan(200);
  await expectInside(dialog.getByRole("button", { name: "Close", exact: true }), dialog);
});
