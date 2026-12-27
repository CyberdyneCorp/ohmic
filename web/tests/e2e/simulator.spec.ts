import { expect, test } from "@playwright/test";
import { expectGoodPage, lamp, netlist, open, readings, run, runWritten, setNetlist, show, showCommands, status } from "./helpers";

test("a circuit is simulated in the page", async ({ page }) => {
  const check = await open(page);
  await show(page, "Netlist");
  await run(page);
  await expect(status(page)).toHaveText("Finished");
  await expect(readings(page)).toContainText("t63");
  await expect(page.locator('[data-pane="scope"]')).toContainText("v(out)");
  check();
});

test("mistakes are shown while typing", async ({ page }) => {
  await open(page);
  await setNetlist(page, "Mistake\nR1 a 0 4k7\n.op\n");
  const messages = page.getByRole("list", { name: "Messages" });
  await expect(messages).toContainText("Line 2");
});

test("a long simulation can be stopped, and another one runs after it", async ({ page }) => {
  const check = await open(page);
  // It records only the end, so it runs for minutes without filling the memory.
  const long = "Long\nV1 a 0 sin(0 1 1k)\nR1 a b 1k\nC1 b 0 1n\n.tran 1n 10 9.9 1n\n";
  await setNetlist(page, long);
  await runWritten(page);
  await expect(status(page)).toHaveText("Running");
  await page.getByRole("button", { name: "Stop the simulation" }).click();
  await expect(status(page)).toHaveText("Stopped");
  await setNetlist(page, "Short\nV1 a 0 1\nR1 a 0 1k\n.op\n");
  await runWritten(page);
  await expect(status(page)).toHaveText("Finished");
  check();
});

test("the simulator fits its width and passes the accessibility rules", async ({ page }) => {
  await open(page);
  await show(page, "Netlist");
  await run(page);
  await expect(status(page)).toHaveText("Finished");
  await expectGoodPage(page);
});

test("a link carries a circuit, and a small one runs", async ({ page, context }) => {
  await context.grantPermissions(["clipboard-read", "clipboard-write"]);
  await open(page);
  await setNetlist(page, "From a link\nV1 a 0 1\nR1 a 0 1k\n.op\n");
  // The editor has taken the text once its result is there.
  await expect(readings(page)).toContainText("-1.000 m");
  await showCommands(page);
  await page.getByRole("button", { name: "Copy link" }).click();
  await expect(page.locator(".tools-notice")).toContainText("copied");
  const link = await page.evaluate(() => navigator.clipboard.readText());
  const other = await context.newPage();
  await other.goto(link);
  await expect(other.locator(".tools-notice")).toContainText("came with the link");
  await expect.poll(() => netlist(other)).toBe("From a link\nV1 a 0 1\nR1 a 0 1k\n.op\n");
  await expect(status(other)).toHaveText("Finished");
});

test("an example opens and runs", async ({ page }) => {
  const check = await open(page, "./#/simulator?example=amplifiers/cascode");
  await expect(lamp(page)).toHaveText(/^Finished in/);
  await expect(status(page)).toHaveText("Finished");
  check();
});

test("the circuit is still there after the page is loaded again", async ({ page }) => {
  await open(page);
  await setNetlist(page, "Kept\nR1 a 0 1k\n");
  await page.waitForTimeout(800);
  await page.reload();
  await expect(page.locator(".cm-line").first()).toHaveText("Kept");
});

test("panes fold and move", async ({ page, isMobile }) => {
  test.skip(isMobile, "a narrow window has tabs instead");
  await open(page);
  const width = async () => (await page.locator('[data-pane="scope"]').boundingBox())?.width ?? 0;
  const before = await width();
  const splitter = page.getByRole("separator", { name: "Width of the circuit" });
  await show(page, "Netlist");
  await splitter.focus();
  await page.keyboard.press("ArrowLeft");
  expect(await width()).toBeGreaterThan(before);
  await page.getByRole("button", { name: "Schematic" }).click();
  await page.getByRole("button", { name: "Netlist", exact: true }).click();
  expect(await width()).toBeGreaterThan(1.5 * before);
  await expectGoodPage(page);
});
