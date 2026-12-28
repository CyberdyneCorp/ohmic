import { readFileSync } from "node:fs";
import { expect, type Locator, type Page, test } from "@playwright/test";
import { expectGoodPage, open, openExample, runWritten, scope as pane, setNetlist, show, status } from "./helpers";

/** Three iterations are too few for some points, which leaves holes. */
const STEPS = `Load-pull at three supplies
.param vcc=5
V1 in 0 portnum 1 z0 50 pwr 20m freq 1g
Rin in 0 50
Bd d 0 i=0.1*(1+v(in))+10*(max(v(d)-{2*vcc},0)+min(v(d),0))
Lc vdd d 1m
Cout d out 1m
Vdd vdd 0 {vcc}
V2 out 0 portnum 2 z0 50
.step param vcc list 5 6 7
.loadpull V2 V1 polar 6 0 1 18 0 340 fund=1g harmonics=5 iterations=3 search=0
.end
`;

const PORTS = `Low-pass filter between two ports
V1 in 0 portnum 1 z0 50
L1 in mid 79.6n
C1 mid 0 63.7p
L2 mid out 79.6n
V2 out 0 portnum 2 z0 50
.sp dec 50 10meg 1g
.end
`;

// Harmonic balance at every point takes some seconds.
test.beforeEach(() => test.slow());

const finished = async (page: Page) => {
  await expect(page.getByRole("button", { name: "Run the circuit" })).toBeEnabled({ timeout: 40_000 });
  await expect(status(page)).toHaveText("Finished");
};

async function simulate(page: Page, text: string): Promise<Locator> {
  await open(page);
  await setNetlist(page, text);
  await runWritten(page);
  await finished(page);
  await show(page, "Oscilloscope");
  return pane(page);
}

const EXAMPLE = readFileSync(new URL("../../../examples/periodic/load_pull.cir", import.meta.url), "utf8");
/** Fewer points take less time, and the search still ends at nearly the same places. */
const COARSE = EXAMPLE.replace("rect 11 -0.8 0.2 11 -0.5 0.5", "rect 6 -0.8 0.2 6 -0.5 0.5");

const press = (scope: Locator, name: string) => scope.getByRole("button", { name, exact: true }).click();
const row = (scope: Locator, name: string) => scope.getByRole("row", { name });
const canvas = (scope: Locator) => scope.locator("canvas");

/** Where a reflection coefficient lies on the screen: the chart is square, with 1.08 at its edge. */
async function placeOf(scope: Locator, re: number, im: number): Promise<{ x: number; y: number }> {
  await canvas(scope).scrollIntoViewIfNeeded();
  const box = (await canvas(scope).boundingBox())!;
  // Texts stand in a column at the left, or in two lines above and below a chart that has no room beside it.
  const legend = box.width < 500 ? 36 : 18;
  const isWide = box.width - 262 > box.height;
  const area = isWide
    ? { left: 262, top: 8, width: box.width - 274, height: box.height - 16 }
    : { left: 12, top: 14 + legend, width: box.width - 24, height: box.height - legend - 54 };
  const radius = Math.min(area.width, area.height) / 2.16;
  return {
    x: box.x + area.left + area.width / 2 + re * radius,
    y: box.y + area.top + area.height / 2 - im * radius,
  };
}

test("a load-pull shows its contours and the best loads", async ({ page }) => {
  await open(page);
  await openExample(page, "Load-pull of a bipolar amplifier");
  // Examples run by themselves.
  await expect(row(pane(page), "Output power")).toContainText("26.04 dBm", { timeout: 40_000 });
  await finished(page);
  await show(page, "Oscilloscope");
  const scope = pane(page);
  await expect(canvas(scope)).toHaveAttribute("aria-label", /Smith chart: Output power, Efficiency/);
  await expect(row(scope, "Output power")).toContainText("+ j3.9");
  await expect(row(scope, "Efficiency")).toContainText("53.52 %");
  await expectGoodPage(page);
  await scope.getByRole("combobox", { name: "Dashed lines" }).selectOption("Power-added efficiency");
  await expect(row(scope, "Power-added efficiency")).toContainText("52.67 %");
  await scope.getByRole("combobox", { name: "Decibel steps" }).selectOption("0.5 dB");
  await press(scope, "Curves");
  await expect(canvas(scope)).toHaveAttribute("aria-label", /Curves/);
});

test("the marker reads the chart by keys and by dragging", async ({ page }) => {
  const scope = await simulate(page, COARSE);
  await press(scope, "Marker");
  const magnitude = scope.getByRole("slider", { name: "Magnitude" });
  await expect(magnitude).toHaveAttribute("aria-valuetext", /^0\.34\d$/);
  await magnitude.focus();
  await page.keyboard.press("ArrowDown");
  await expect(magnitude).toHaveAttribute("aria-valuetext", /^0\.3[34]0$/);
  await expect(row(scope, "Impedance").last()).toContainText("Ω");
  await expectGoodPage(page);
  // A press moves the marker, and so does a drag that begins on it.
  const middle = await placeOf(scope, 0, 0);
  await page.mouse.click(middle.x, middle.y);
  await expect.poll(async () => Number(await magnitude.getAttribute("aria-valuetext"))).toBeLessThan(0.03);
  const start = await placeOf(scope, 0, 0);
  const end = await placeOf(scope, -0.5, 0);
  await page.mouse.move(start.x, start.y);
  await page.mouse.down();
  await page.mouse.move(end.x, end.y, { steps: 5 });
  await page.mouse.up();
  await expect.poll(async () => Number(await magnitude.getAttribute("aria-valuetext"))).toBeCloseTo(0.5, 1);
  await expect(row(scope, "Impedance").last()).toContainText(/1[5-8]\.\d+ [+−] j/);
});

test("a finger drags the marker down, and the page stays", async ({ page, isMobile }) => {
  test.skip(!isMobile, "needs a touch screen");
  const scope = await simulate(page, COARSE);
  await press(scope, "Marker");
  const angle = scope.getByRole("slider", { name: "Angle" });
  await expect(angle).toHaveAttribute("aria-valuetext", /^16\d\.\d°$/);
  const [from, to] = [await placeOf(scope, -0.338, 0.07), await placeOf(scope, -0.338, -0.4)];
  const before = await page.evaluate(() => scrollY);
  const session = await page.context().newCDPSession(page);
  const touch = (type: "touchStart" | "touchMove", y: number) =>
    session.send("Input.dispatchTouchEvent", { type, touchPoints: [{ x: from.x, y }] });
  await touch("touchStart", from.y);
  for (const share of [0.25, 0.5, 0.75, 1]) await touch("touchMove", from.y + share * (to.y - from.y));
  await session.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
  await expect(angle).toHaveAttribute("aria-valuetext", /^-1(2|3)\d\.\d°$/);
  expect(await page.evaluate(() => scrollY)).toBe(before);
});

test("steps and points without a solution", async ({ page, isMobile }) => {
  const scope = await simulate(page, STEPS);
  await expect(scope).toContainText("10 of 91 points did not converge. A cross marks each one.");
  await expect(row(scope, "Output power, vcc=7")).toContainText("25.49 dBm");
  await scope.getByRole("combobox", { name: "Measured step" }).selectOption("vcc=7");
  await expect(scope).toContainText("The contours are those of the step vcc=7");
  await expectGoodPage(page);
  if (!isMobile) {
    // The long list of warnings scrolls by keys, though none of them has a button.
    const messages = page.getByRole("list", { name: "Messages" });
    await expect(messages.getByRole("button")).toHaveCount(0);
    await messages.focus();
    await page.keyboard.press("End");
    await expect.poll(() => messages.evaluate((list) => list.scrollTop)).toBeGreaterThan(0);
  }
  // Next to the short circuit all points were solved; at the rim nothing gets into the load.
  await press(scope, "Marker");
  const magnitude = scope.getByRole("slider", { name: "Magnitude" });
  await magnitude.focus();
  for (let i = 0; i < 100; i++) await page.keyboard.press("ArrowUp");
  await expect(magnitude).toHaveAttribute("aria-valuetext", "1.000");
  const table = scope.getByRole("table", { name: "Marker" });
  await expect(table.getByRole("row", { name: "Output power" })).toContainText("−∞ dBm");
});

test("the chart of a load-pull is saved", async ({ page }) => {
  const scope = await simulate(page, COARSE);
  const save = async (name: string) => {
    const waiting = page.waitForEvent("download");
    await press(scope, name);
    const download = await waiting;
    return { name: download.suggestedFilename(), content: readFileSync(await download.path()) };
  };
  const picture = await save("PNG");
  expect(picture.name).toBe("load-pull-of-a-bipolar-amplifier-smith.png");
  expect(picture.content.subarray(1, 4).toString()).toBe("PNG");
  const values = (await save("CSV")).content.toString().trimEnd().split("\n");
  expect(values).toHaveLength(37);
  expect(values[0]).toContain("Resistance (Ω),Reactance (Ω),Output power (dBm),Efficiency (%)");
});

test("reflections of ports lie on the same chart", async ({ page }) => {
  const scope = await simulate(page, PORTS);
  await press(scope, "Smith chart");
  await expect(canvas(scope)).toHaveAttribute("aria-label", /Smith chart: s_1_1$/);
  await expect(scope).toContainText("Impedances are multiples of the z0 of the port");
  await expectGoodPage(page);
});
