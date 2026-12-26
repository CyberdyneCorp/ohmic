import { readFileSync } from "node:fs";
import AxeBuilder from "@axe-core/playwright";
import { expect, type Locator, type Page, test } from "@playwright/test";

const CLIPPED = `Clipped sine
V1 in 0 sin(0 5 1k)
R1 in out 1k
D1 out 0 d
D2 0 out d
.model d d
.tran 1u 10m
.save v(in) v(out)
.end
`;

const LOOP = `Loop gain
E1 a 0 in 0 1000
V1 in 0 dc 0 ac 1
R1 a b 1k
C1 b 0 159n
R2 b out 100k
C2 out 0 15.9p
.ac dec 50 1 100meg
.save v(out)
.end
`;

async function simulate(page: Page, text: string): Promise<Locator> {
  await page.goto("./");
  await page.getByRole("tab", { name: "Netlist" }).click();
  await page.getByRole("textbox", { name: "Netlist" }).fill(text);
  await page.getByRole("button", { name: "Run", exact: true }).click();
  const status = page.getByRole("region", { name: "Readings" }).getByRole("status");
  await expect(status).toHaveText("Finished");
  return page.getByRole("region", { name: "Oscilloscope" });
}

const press = (scope: Locator, name: string) =>
  scope.getByRole("button", { name, exact: true }).click();

const row = (scope: Locator, name: string) => scope.getByRole("row", { name });

const perDivision = (scope: Locator) =>
  scope.getByRole("group", { name: "Horizontal" }).getByRole("slider", { name: "Per division" });

/** How many pixels of the canvas have nearly a colour. */
const pixels = (scope: Locator, colour: [number, number, number]) =>
  scope.locator("canvas").evaluate((canvas: HTMLCanvasElement, [r, g, b]) => {
    const { data } = canvas.getContext("2d")!.getImageData(0, 0, canvas.width, canvas.height);
    let count = 0;
    for (let i = 0; i < data.length; i += 4) {
      const off = Math.abs(data[i]! - r) + Math.abs(data[i + 1]! - g) + Math.abs(data[i + 2]! - b);
      if (off < 24) count++;
    }
    return count;
  }, colour);

test("the time view draws, measures and moves", async ({ page }) => {
  const scope = await simulate(page, CLIPPED);
  await expect(row(scope, "Frequency")).toContainText("1.000 kHz");
  await expect.poll(() => pixels(scope, [255, 206, 84])).toBeGreaterThan(300);
  await expect(perDivision(scope)).toHaveAttribute("aria-valuetext", "1.00 ms");

  const screen = scope.getByRole("group", { name: /^Screen/ });
  await screen.focus();
  await page.keyboard.press("+");
  await expect(perDivision(scope)).toHaveAttribute("aria-valuetext", "667 µs");
  const box = (await screen.boundingBox())!;
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.mouse.down();
  await page.mouse.move(box.x + box.width / 4, box.y + box.height / 2, { steps: 4 });
  await page.mouse.up();
  const position = scope
    .getByRole("group", { name: "Horizontal" })
    .getByRole("slider", { name: "Position" });
  await expect(position).not.toHaveAttribute("aria-valuetext", "5.00 ms");
  await page.keyboard.press("0");
  await expect(perDivision(scope)).toHaveAttribute("aria-valuetext", "1.00 ms");
});

test("the wheel scrolls the page until the screen has the focus", async ({ page, isMobile }) => {
  test.skip(isMobile, "phones have no wheel");
  const scope = await simulate(page, CLIPPED);
  const screen = scope.getByRole("group", { name: /^Screen/ });
  await screen.hover();
  await page.mouse.wheel(0, -200);
  await expect(perDivision(scope)).toHaveAttribute("aria-valuetext", "1.00 ms");
  await screen.click();
  await page.mouse.wheel(0, -200);
  await expect(perDivision(scope)).not.toHaveAttribute("aria-valuetext", "1.00 ms");
});

test("two fingers zoom", async ({ page, isMobile }) => {
  test.skip(!isMobile, "needs a touch screen");
  const scope = await simulate(page, CLIPPED);
  const screen = scope.getByRole("group", { name: /^Screen/ });
  await screen.scrollIntoViewIfNeeded();
  const box = (await screen.boundingBox())!;
  const session = await page.context().newCDPSession(page);
  const y = box.y + box.height / 2;
  const touch = (type: "touchStart" | "touchMove", apart: number) =>
    session.send("Input.dispatchTouchEvent", {
      type,
      touchPoints: [-1, 1].map((side, id) => ({ x: box.x + box.width / 2 + side * apart, y, id })),
    });
  await touch("touchStart", 30);
  for (const apart of [40, 60, 80, 100]) await touch("touchMove", apart);
  await session.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
  await expect(perDivision(scope)).not.toHaveAttribute("aria-valuetext", "1.00 ms");
});

test("cursors are dragged", async ({ page }) => {
  const scope = await simulate(page, CLIPPED);
  await press(scope, "Cursors");
  await expect(row(scope, "1 / Δt")).toContainText("250.0 Hz");
  const canvas = scope.locator("canvas");
  await canvas.scrollIntoViewIfNeeded();
  const box = (await canvas.boundingBox())!;
  // The plot begins 16 and ends 12 pixels from the sides, and A stands at 30 %.
  const at = (share: number) => box.x + 16 + (box.width - 28) * share;
  await page.mouse.move(at(0.3), box.y + box.height / 2);
  await page.mouse.down();
  await page.mouse.move(at(0.6), box.y + box.height / 2, { steps: 5 });
  await page.mouse.up();
  await expect(row(scope, "1 / Δt")).toContainText(/(9[5-9]\d\.\d Hz|1\.0\d\d kHz)/);
});

test("the spectrum of a clipped sine has odd harmonics", async ({ page }) => {
  const scope = await simulate(page, CLIPPED);
  await press(scope, "Spectrum");
  await expect(row(scope, "Fundamental")).toContainText("1.00000 kHz");
  const lines = scope.getByRole("group", { name: "Highest lines" }).getByRole("row");
  await expect(lines.nth(1)).toContainText("1.0000 kHz");
  await expect(lines.nth(2)).toContainText("3.0000 kHz");
  await expect(lines.nth(3)).toContainText("5.0000 kHz");
  await press(scope, "Spectrogram");
  await expect(scope.locator("canvas")).toHaveAttribute("aria-label", /Spectrogram: v\(out\)/);
});

test("a loop gain has margins", async ({ page }) => {
  const scope = await simulate(page, LOOP);
  await scope.getByRole("combobox", { name: "Loop gain" }).selectOption("v(out)");
  // Poles at 1.001 and 100.1 kHz: the gain is 1 at 309 kHz, where 18.2 degrees are left.
  await expect(row(scope, "Phase margin")).toContainText(/18\.\d°/);
  await press(scope, "Nyquist");
  await expect(row(scope, "Unity-gain frequency")).toContainText("kHz");
});

test("pictures and values are saved", async ({ page }) => {
  const scope = await simulate(page, CLIPPED);
  const save = async (name: string) => {
    const waiting = page.waitForEvent("download");
    await press(scope, name);
    const download = await waiting;
    return { name: download.suggestedFilename(), content: readFileSync(await download.path()) };
  };
  const picture = await save("PNG");
  expect(picture.name).toBe("clipped-sine-time.png");
  expect(picture.content.subarray(1, 4).toString()).toBe("PNG");
  const values = await save("CSV");
  expect(values.name).toBe("clipped-sine-time.csv");
  const [head, first] = values.content.toString().split("\n");
  expect(head).toBe("Time (s),v(in) (V),v(out) (V)");
  expect(first!.split(",").map(Number)).toEqual([0, 0, 0]);
});

test("every view fits and passes the accessibility rules", async ({ page }) => {
  const scope = await simulate(page, CLIPPED);
  await press(scope, "Cursors");
  for (const view of ["Time", "Spectrum", "Spectrogram", "XY"]) {
    await press(scope, view);
    await expect(scope.locator("canvas")).toHaveAttribute("aria-label", new RegExp(view));
    const width = await page.evaluate(() => document.documentElement.scrollWidth - innerWidth);
    expect(width).toBeLessThanOrEqual(0);
    const { violations } = await new AxeBuilder({ page }).include(".workbench-scope").analyze();
    expect(violations.map(({ id, nodes }) => [view, id, nodes.map(({ html }) => html)])).toEqual([]);
  }
});
