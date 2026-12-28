/** What people do in the simulator, across its parts. */

import { deflateRawSync } from "node:zlib";
import { expect, type Page, test } from "@playwright/test";
import {
  expectGoodPage,
  lamp,
  netlist,
  open,
  openExample,
  readings,
  run,
  scope,
  setNetlist,
  show,
  showCommands,
  status,
} from "./helpers";

const sheet = (page: Page) => page.getByRole("application", { name: "Drawing" });
const field = (page: Page, name: string) => page.getByRole("textbox", { name });

/** The drawing shows a change in the next frame. */
const nextFrame = (page: Page) =>
  page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));

/** Selects a part of the first drawing with the keyboard, which works on every screen. */
async function select(page: Page, name: string): Promise<void> {
  await show(page, "Schematic");
  await sheet(page).focus();
  for (let step = 0; step < 12; step++) {
    await page.keyboard.press(".");
    await nextFrame(page);
    const input = field(page, "Name");
    if ((await input.isVisible()) && (await input.inputValue()) === name) return;
  }
  throw new Error(`there is no ${name}`);
}

test("a new value is simulated after a short pause, and undone", async ({ page }) => {
  const check = await open(page);
  await expect(readings(page)).toContainText("470.4 µ");
  await select(page, "C1");
  await field(page, "Capacitance").fill("220n");
  // Time constants of 470 and 220 µs.
  await expect(readings(page)).toContainText(/22\d\.\d µ/);
  await expect(lamp(page)).toHaveText(/^Finished in/);
  expect(await netlist(page)).toContain("C1 out 0 220n");
  await sheet(page).focus();
  await page.keyboard.press("Control+z");
  await expect(readings(page)).toContainText("470.4 µ");
  check();
});

test("probes choose the channels of the oscilloscope", async ({ page }) => {
  await open(page);
  const channels = scope(page).locator(".scope-trace");
  await expect(channels).toHaveText(["v(in)", "v(out)"]);
  await select(page, "V1");
  // The probe on the output is the last part.
  const probe = page.locator(".sch-part.selected.voltage-probe").filter({ hasText: "v(out)" });
  for (let step = 0; step < 12 && (await probe.count()) === 0; step++) {
    await page.keyboard.press(".");
    await nextFrame(page);
  }
  await expect(probe).toHaveCount(1);
  await page.keyboard.press("Delete");
  await expect(channels).toHaveText(["v(in)"]);
  await page.keyboard.press("Control+z");
  await expect(channels).toHaveText(["v(in)", "v(out)"]);
});

test("a mistake leads back to the component", async ({ page }) => {
  await open(page);
  await select(page, "R1");
  await field(page, "Resistance").fill("{missing}");
  await expect(lamp(page)).toHaveText("1 error");
  await show(page, "Results");
  await expect(readings(page)).toContainText("missing");
  await page.keyboard.press("Escape");
  await readings(page).getByRole("button", { name: "R1" }).click();
  await expect(sheet(page)).toBeVisible();
  await expect(field(page, "Name")).toHaveValue("R1");
  await expect(page.locator(".sch-messages .error")).toContainText("missing");
  await expectGoodPage(page);
  await show(page, "Results");
  await readings(page).getByRole("button", { name: /^Line \d/ }).click();
  await expect(field(page, "Netlist")).toBeFocused();
});

test("edits of the text stay until the drawing is asked for", async ({ page }) => {
  await open(page);
  await show(page, "Netlist");
  await expect(page.getByText("This text comes from the drawing.")).toBeVisible();
  await setNetlist(page, "By hand\nV1 a 0 3\nR1 a 0 1k\n.op\n");
  await expect(page.getByText("the drawing does not show the edits")).toBeVisible();
  await expect(readings(page)).toContainText("-3.000 m");
  await select(page, "R1");
  await field(page, "Resistance").fill("2k");
  await expect(page.getByText("it runs instead of this drawing")).toBeVisible();
  expect(await netlist(page)).toContain("By hand");
  await expectGoodPage(page);

  // Both come back with the page.
  await page.waitForTimeout(800);
  await page.reload();
  await show(page, "Schematic");
  await expect(page.getByText("it runs instead of this drawing")).toBeVisible();
  await expect(sheet(page).locator(".sch-part")).not.toHaveCount(0);
  expect(await netlist(page)).toContain("By hand");
  await page.locator('[data-pane="schematic"]').getByRole("button", { name: "Use the drawing" }).click();
  await expect.poll(() => netlist(page)).toContain("R1 in out 2k");
  await show(page, "Netlist");
  await expect(page.getByText("Your text is kept")).toBeVisible();
  await page.getByRole("button", { name: "File", exact: true }).click();
  await expect(page.getByRole("menuitem", { name: /Restore By hand/ })).toBeVisible();
});

test("a netlist becomes a drawing, and small edits move nothing", async ({ page }) => {
  const check = await open(page);
  await openExample(page, "Two stacked transistors");
  await show(page, "Netlist");
  await expect(page.getByText("This netlist has no drawing yet.")).toBeVisible();
  await page.locator('[data-pane="netlist"]').getByRole("button", { name: "Draw it" }).click();
  // The sheet comes to the front, with every part of the text.
  await expect(sheet(page)).toBeVisible();
  await expect(page.getByText("Drawn from the netlist")).toBeVisible();
  await expect(sheet(page).locator(".sch-part")).not.toHaveCount(0);
  await expect(lamp(page)).toHaveText(/^Finished in/);
  await expectGoodPage(page);
  const places = () =>
    sheet(page)
      .locator(".sch-part")
      .evaluateAll((parts) => parts.map((part) => part.getAttribute("transform") ?? part.innerHTML).sort());
  const before = await places();

  await show(page, "Netlist");
  await setNetlist(page, `${(await netlist(page)).replace(/^(R\w+ \w+ \w+) \S+$/m, "$1 1.23k")}`);
  await page.locator('[data-pane="netlist"]').getByRole("button", { name: "Draw it" }).click();
  await expect(sheet(page)).toContainText("1.23 kΩ");
  expect(await places()).toHaveLength(before.length);
  await sheet(page).focus();
  await page.keyboard.press("Control+z");
  await expect(sheet(page)).not.toContainText("1.23 kΩ");
  expect(await netlist(page)).toContain("1.23k");
  await page.keyboard.press("Control+z");
  await expect(sheet(page).locator(".sch-part")).toHaveCount(0);
  await show(page, "Netlist");
  await expect(page.getByText("This netlist has no drawing yet.")).toBeVisible();
  check();
});

test("a netlist with an error leaves the drawing alone", async ({ page }) => {
  await open(page);
  await setNetlist(page, "Wrong\nV1 a 0 1\nD1 a 0 none\n.op\n");
  await page.locator('[data-pane="netlist"]').getByRole("button", { name: "Draw it" }).click();
  await expect(page.locator('[data-pane="netlist"]').getByText(/Not drawn, because of an error in line 3/)).toBeVisible();
  await expectGoodPage(page);
  await show(page, "Schematic");
  await expect(sheet(page).locator(".sch-part")).not.toHaveCount(0);
  await expect(sheet(page)).toContainText("C1");
});

test("a drawing goes into a link and runs where it is opened", async ({ page, context }) => {
  await context.grantPermissions(["clipboard-read", "clipboard-write"]);
  await open(page);
  await select(page, "R1");
  await field(page, "Resistance").fill("3.3k");
  await expect(lamp(page)).toHaveText(/^Finished in/);
  await showCommands(page);
  await page.getByRole("button", { name: "Copy link" }).click();
  await expect(page.locator(".tools-notice")).toContainText("copied");
  const link = await page.evaluate(() => navigator.clipboard.readText());
  const other = await (await context.browser()!.newContext()).newPage();
  const check = await open(other, link);
  await expect(lamp(other)).toHaveText(/^Finished in/);
  await expect(other.locator(".sch-canvas")).toContainText("3.3 kΩ");
  await expect(scope(other)).toContainText("v(out)");
  check();
  await other.context().close();
});

const linkTo = (circuit: unknown) =>
  `./#/simulator?circuit=a${deflateRawSync(JSON.stringify(circuit)).toString("base64url")}`;

test("a large circuit from a link waits for the Run button", async ({ page }) => {
  const text = `Large\nV1 a 0 1\nR1 a 0 1k\n.op\n${"* a note\n".repeat(1200)}.end\n`;
  const check = await open(page, linkTo({ kind: "netlist", netlist: { text, files: {} } }));
  await expect(page.locator(".tools-notice")).toContainText("Press Run");
  await expect(lamp(page)).toHaveText("Ready");
  await run(page);
  await expect(lamp(page)).toHaveText(/^Finished in/);
  check();
});

test("damaged links and hostile names do no harm", async ({ page }) => {
  const hostile = "<img src=x onerror=alert(1)>";
  const wrong = { version: 1, title: "", directives: "", wires: [], components: [{ id: "a", kind: hostile }] };
  const check = await open(page, linkTo({ kind: "schematic", schematic: wrong }));
  await expect(page.locator(".tools-notice")).toContainText("cannot be read");
  await expect(status(page)).toHaveText("Finished");

  const text = `${hostile}\nV1 ${hostile} 0 1\nR1 a 0 ${hostile}\n.op\n`;
  await page.goto(linkTo({ kind: "netlist", netlist: { text, files: { [hostile]: hostile } } }));
  await expect(lamp(page)).toHaveAttribute("data-state", "error");
  await expect(page.locator(".cm-line").first()).toHaveText(hostile);
  expect(await page.locator("img").count()).toBe(0);
  check();
});

test("no id in a link reaches the objects of the page", async ({ page }) => {
  const part = { rotation: 0, mirrored: false, values: {} };
  const components = [
    { ...part, id: "__proto__", kind: "njf", name: "J1", at: { x: 0, y: 0 } },
    { ...part, id: "g", kind: "ground", name: "0", at: { x: 3, y: 2 } },
    { ...part, id: "r", kind: "resistor", name: "R1", at: { x: 0, y: 0 } },
  ];
  const schematic = { version: 1, title: "x", directives: ".op", wires: [], components };
  const check = await open(page, linkTo({ kind: "schematic", files: {}, schematic }));
  // On a phone the values come to the front when the run is over.
  await expect(lamp(page)).toHaveText(/^Finished in/);
  await show(page, "Schematic");
  await expect(sheet(page).locator(".sch-part")).toHaveCount(3);
  await expect(page.locator(".tools-notice")).toContainText("came with the link");
  const leaked = await page.evaluate(() => Object.keys(Object.getPrototypeOf({})));
  expect(leaked).toEqual([]);
  check();
});

test("a script in a netlist gives no warning of the editor", async ({ page }) => {
  const check = await open(page);
  await setNetlist(page, "Script\nR1 a 0 1k\n.control\nrun\nprint v(a) all\n.endc\n.end\n");
  await expect(lamp(page)).toHaveText("1 error");
  check();
});

test("an edit just before a reload is not lost", async ({ page }) => {
  await open(page);
  await setNetlist(page, "Quick\nR1 a 0 1k\n.op\n");
  await page.reload();
  await expect.poll(() => netlist(page)).toContain("Quick");
});

test("a new drawing is a start and no error", async ({ page }) => {
  const check = await open(page);
  await show(page, "Schematic");
  await page.getByRole("button", { name: "Drawings", exact: true }).click();
  await page.getByRole("button", { name: "New drawing" }).click();
  await expect(lamp(page)).toHaveText("Empty drawing");
  await expect(lamp(page)).toHaveAttribute("data-state", "ready");
  await expect(readings(page)).not.toContainText("no elements");
  await sheet(page).focus();
  for (const key of ["4", "Enter", "Escape", "Escape"]) await page.keyboard.press(key);
  await expect(lamp(page)).toHaveText("No analysis yet");
  await expect(lamp(page)).toHaveAttribute("data-state", "ready");
  check();
});

test("an example drawing runs, and its spectrum is analysed", async ({ page }) => {
  const check = await open(page);
  await openExample(page, "Push-pull");
  await expect(status(page)).toHaveText("Finished");
  await show(page, "Oscilloscope");
  await scope(page).getByRole("button", { name: "Spectrum", exact: true }).click();
  await expect(scope(page).getByRole("row", { name: "Fundamental" })).toContainText("kHz");
  await expect(scope(page).getByRole("row", { name: /^THD/ }).first()).toContainText("%");
  await expectGoodPage(page);
  check();
});

test("keys run and stop from anywhere, and a stopped circuit rests", async ({ page, isMobile }) => {
  test.skip(isMobile, "a phone has no keys");
  await open(page);
  await setNetlist(page, "Long\nV1 a 0 sin(0 1 1k)\nR1 a b 1k\nC1 b 0 1n\n.tran 1n 10 9.9 1n\n");
  await showCommands(page);
  await page.getByRole("button", { name: "Copy link" }).focus();
  await page.keyboard.press("Control+Enter");
  await expect(lamp(page)).toHaveText("Running");
  await page.keyboard.press("Control+.");
  await expect(lamp(page)).toHaveText("Stopped");
  await page.getByRole("button", { name: "Keys", exact: true }).click();
  await expectGoodPage(page);
});

test("the switch turns running after changes off", async ({ page }) => {
  await open(page);
  await showCommands(page);
  await page.getByRole("checkbox", { name: "Run after changes" }).uncheck();
  await select(page, "C1");
  await field(page, "Capacitance").fill("220n");
  await expect(lamp(page)).toHaveText("Changed. Press Run.");
  await expect(readings(page)).toContainText("470.4 µ");
  await run(page);
  await expect(readings(page)).toContainText(/22\d\.\d µ/);
});
