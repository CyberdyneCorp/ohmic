/** The schematic editor with real pointers and keys. */

import { readFileSync } from "node:fs";
import AxeBuilder from "@axe-core/playwright";
import { expect, type Locator, type Page, test } from "@playwright/test";

const sheet = (page: Page): Locator => page.getByRole("application", { name: "Drawing" });
const part = (page: Page, name: string) => page.getByRole("button", { name, exact: true });
const status = (page: Page) => page.getByRole("region", { name: "Readings" }).getByRole("status");
/** Pixels for one step of the grid in an empty drawing. */
const STEP = 15;

async function openDrawing(page: Page, name: string): Promise<void> {
  await page.getByRole("tab", { name: "Schematic" }).click();
  await part(page, "Drawings").click();
  const dialog = page.getByRole("dialog", { name: "Drawings" });
  await dialog.getByRole("button", { name }).last().click();
  await expect(dialog).toBeHidden();
}

/** The place of a grid point of an empty drawing, whose origin is in the middle. */
async function at(page: Page, x: number, y: number): Promise<{ x: number; y: number }> {
  await sheet(page).evaluate((element) => element.scrollIntoView({ block: "center" }));
  const box = await sheet(page).boundingBox();
  if (!box) throw new Error("the sheet is not visible");
  const scale = Math.min(STEP * 1.3, box.width / 5, box.height / 5);
  return { x: box.x + box.width / 2 + x * scale, y: box.y + box.height / 2 + y * scale };
}

async function put(page: Page, name: string, x: number, y: number): Promise<void> {
  await part(page, name).click();
  const place = await at(page, x, y);
  await page.mouse.click(place.x, place.y);
}

async function drag(page: Page, from: [number, number], to: [number, number]): Promise<void> {
  const [start, end] = [await at(page, ...from), await at(page, ...to)];
  await page.mouse.move(start.x, start.y);
  await page.mouse.down();
  await page.mouse.move((start.x + end.x) / 2, start.y, { steps: 3 });
  await page.mouse.move(end.x, end.y, { steps: 5 });
  await page.mouse.up();
}

async function netlist(page: Page): Promise<string> {
  await page.getByRole("tab", { name: "Netlist" }).click();
  const box = page.getByRole("textbox", { name: "Netlist" });
  const text = await box.evaluate((element) =>
    element instanceof HTMLTextAreaElement ? element.value : (element as HTMLElement).innerText,
  );
  await page.getByRole("tab", { name: "Schematic" }).click();
  return text;
}

test.beforeEach(async ({ page }) => {
  await page.goto("./");
  await openDrawing(page, "New drawing");
});

test.describe("with a mouse", () => {
  test.skip(({ isMobile }) => isMobile, "a phone has none");

  test("a divider is drawn, wired and simulated", async ({ page }) => {
    await put(page, "Voltage source", -6, 0);
    await put(page, "Resistor", 0, -4);
    await put(page, "Resistor", 6, 0);
    // The second one stays selected, so the keyboard turns it.
    await page.keyboard.press("r");
    await put(page, "Ground", -6, 4);
    await drag(page, [-6, -2], [-2, -4]);
    await drag(page, [2, -4], [6, -2]);
    await drag(page, [6, 2], [-6, 4]);
    await drag(page, [-6, 2], [-6, 4]);
    await put(page, "Net label", 6, -4);
    await page.getByRole("textbox", { name: "Net name" }).fill("mid");
    await put(page, "Voltage probe", 4, -4);
    await page.keyboard.press("Escape");
    await page.getByRole("textbox", { name: "Analyses and other statements" }).fill(".op");

    const text = await netlist(page);
    expect(text).toContain("V1 v1_plus 0 dc 5");
    expect(text).toContain("R1 v1_plus mid 1k");
    expect(text).toContain("R2 mid 0 1k");
    expect(text).toContain(".save v(mid)");
    await part(page, "Run").click();
    await expect(status(page)).toHaveText("Finished");
    await expect(sheet(page).locator(".sch-reading")).toHaveText("5.00 V");
    await expect(sheet(page).locator(".voltage-probe")).toContainText("2.50 V");
  });

  test("a wire is drawn with clicks, and undone", async ({ page }) => {
    await put(page, "Resistor", -4, 0);
    await put(page, "Capacitor", 6, 4);
    for (const [x, y] of [
      [-2, 0],
      [1, 2],
      [4, 4],
    ] as const) {
      const place = await at(page, x, y);
      await page.mouse.move(place.x, place.y);
      await page.mouse.click(place.x, place.y);
    }
    await expect(sheet(page).locator(".sch-wire")).not.toHaveCount(0);
    expect(await netlist(page)).toContain("C1 r1_b c1_b 100n");
    await part(page, "Undo").click();
    await expect(sheet(page).locator(".sch-wire")).toHaveCount(0);
    await part(page, "Redo").click();
    await expect(sheet(page).locator(".sch-wire")).not.toHaveCount(0);
  });

  test("a part is dragged from the bin into a wire", async ({ page }) => {
    await part(page, "Draw wires").click();
    await drag(page, [-8, 0], [8, 0]);
    await expect(sheet(page).locator(".sch-wire")).toHaveCount(1);
    const from = await part(page, "Inductor").boundingBox();
    const to = await at(page, 0, 0);
    if (!from) throw new Error("no inductor");
    await page.mouse.move(from.x + 10, from.y + 10);
    await page.mouse.down();
    await page.mouse.move(to.x, to.y, { steps: 6 });
    await page.mouse.up();
    await expect(sheet(page).locator(".sch-wire")).toHaveCount(2);
    expect(await netlist(page)).toContain("L1 l1_a l1_b 1m");
  });

  test("parts are framed, copied and pasted", async ({ page }) => {
    await put(page, "Diode", -5, -3);
    await put(page, "NPN transistor", -5, 3);
    await drag(page, [-9, -6], [0, 6]);
    await expect(sheet(page).locator(".sch-selection")).toHaveCount(2);
    await page.keyboard.press("Control+c");
    await page.keyboard.press("Control+v");
    const place = await at(page, 6, 0);
    await page.mouse.click(place.x, place.y);
    const text = await netlist(page);
    for (const name of ["D1", "D2", "Q1", "Q2"]) expect(text).toContain(`\n${name} `);
  });

  test("wires follow a part that is moved", async ({ page }) => {
    await put(page, "Resistor", -5, 0);
    await put(page, "Resistor", 5, 0);
    await drag(page, [-3, 0], [3, 0]);
    await drag(page, [5, 0], [5, 4]);
    const text = await netlist(page);
    expect(text).toContain("R2 r1_b r2_b 1k");
    await expect(sheet(page).locator(".sch-wire")).toHaveCount(2);
  });
});

test("keys alone draw a circuit", async ({ page, isMobile }) => {
  test.skip(isMobile, "a phone has none");
  const canvas = sheet(page);
  await canvas.focus();
  await page.keyboard.press("1");
  await page.keyboard.press("Enter");
  await page.keyboard.press("Escape");
  await page.keyboard.press("g");
  for (let step = 0; step < 6; step++) await page.keyboard.press("ArrowRight");
  await page.keyboard.press("Enter");
  await page.keyboard.press("Escape");
  await page.keyboard.press("w");
  await page.keyboard.press("Enter");
  for (let step = 0; step < 4; step++) await page.keyboard.press("ArrowLeft");
  await page.keyboard.press("Enter");
  expect(await netlist(page)).toContain("R1 r1_a 0 1k");
  await canvas.focus();
  await page.keyboard.press(".");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("textbox", { name: "Name", exact: true })).toBeVisible();
  await page.keyboard.type("4k7");
  await expect(page.getByText("is not a number: write 4.7k", { exact: true })).toBeVisible();
});

test("values are read as SPICE reads them", async ({ page }) => {
  await part(page, "Resistor").click();
  const place = await at(page, 0, 0);
  await page.mouse.click(place.x, place.y);
  const value = page.getByRole("textbox", { name: "Resistance" });
  await value.fill("1M");
  await expect(page.getByText("= 1.00 mΩ. M means milli in SPICE")).toBeVisible();
  await value.fill("2.2meg");
  await expect(page.getByText("= 2.20 MΩ")).toBeVisible();
});

test("a drawing is saved to a file and opened again", async ({ page }) => {
  await openDrawing(page, "Sallen-Key");
  const before = await netlist(page);
  await part(page, "Drawings").click();
  const [download] = await Promise.all([
    page.waitForEvent("download"),
    page.getByRole("button", { name: "Save to a file" }).click(),
  ]);
  expect(download.suggestedFilename()).toBe("sallen-key-low-pass-filter.ohmic.json");
  const saved = readFileSync(await download.path());
  const input = page.locator('input[type="file"][accept*="json"]');
  await input.setInputFiles({
    name: "bad.json",
    mimeType: "application/json",
    buffer: Buffer.from("{}"),
  });
  await expect(page.getByRole("dialog").getByRole("alert")).toContainText("version");
  await page.getByRole("button", { name: "New drawing" }).click();
  await part(page, "Drawings").click();
  await input.setInputFiles({ name: "a.json", mimeType: "application/json", buffer: saved });
  await expect(page.getByRole("dialog")).toBeHidden();
  expect(await netlist(page)).toBe(before);
});

test("a changed drawing is still there after a reload", async ({ page }) => {
  await openDrawing(page, "Zener regulator");
  await page.getByRole("textbox", { name: "Title" }).fill("My own supply");
  await page.reload();
  await part(page, "Drawings").click();
  await page.getByRole("dialog").getByRole("button", { name: "My own supply" }).click();
  expect(await netlist(page)).toContain("My own supply");
});

test("fingers place, wire, move and zoom", async ({ page, isMobile }) => {
  test.skip(!isMobile, "needs a touch screen");
  await part(page, "Resistor").tap();
  const middle = await at(page, 0, 0);
  await page.touchscreen.tap(middle.x, middle.y);
  await expect(sheet(page).locator(".sch-part")).toHaveCount(1);
  const [pin, end] = [await at(page, 2, 0), await at(page, 6, 4)];
  await page.touchscreen.tap(pin.x, pin.y);
  await page.touchscreen.tap(end.x, end.y);
  await page.touchscreen.tap(end.x, end.y);
  await expect(sheet(page).locator(".sch-wire")).toHaveCount(2);

  const world = sheet(page).locator("svg > g");
  const before = await world.getAttribute("transform");
  const client = await page.context().newCDPSession(page);
  const touch = (type: string, points: { x: number; y: number }[]) =>
    client.send("Input.dispatchTouchEvent", {
      type: type as "touchStart",
      touchPoints: points.map((point, id) => ({ ...point, id })),
    });
  const { x, y } = middle;
  await touch("touchStart", [
    { x: x - 30, y: y - 60 },
    { x: x + 30, y: y - 60 },
  ]);
  await touch("touchMove", [
    { x: x - 90, y: y - 60 },
    { x: x + 90, y: y - 60 },
  ]);
  await touch("touchEnd", []);
  expect(await world.getAttribute("transform")).not.toBe(before);
  await expect(sheet(page).locator(".sch-part")).toHaveCount(1);
});

test("the editor passes the accessibility rules", async ({ page }) => {
  await openDrawing(page, "Common-emitter");
  const scan = async () => {
    const { violations } = await new AxeBuilder({ page }).include(".sch").analyze();
    expect(violations.map(({ id, nodes }) => [id, nodes.map(({ html }) => html)])).toEqual([]);
  };
  await scan();
  await sheet(page).focus();
  await page.keyboard.press(".");
  await scan();
  await part(page, "Keys and help").click();
  await scan();
  await page.keyboard.press("Escape");
  await part(page, "Drawings").click();
  await scan();
  const width = await page.evaluate(() => document.documentElement.scrollWidth - innerWidth);
  expect(width).toBeLessThanOrEqual(0);
});
