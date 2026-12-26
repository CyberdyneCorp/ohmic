import { readFile } from "node:fs/promises";
import AxeBuilder from "@axe-core/playwright";
import { expect, type Locator, type Page, test } from "@playwright/test";

const DIVIDER = "Divider\nV1 in 0 10\nR1 in out 1k\nR2 out 0 1k\n.op\n.end\n";

const paper = (page: Page) => page.getByRole("textbox", { name: "Netlist" });
const readings = (page: Page) => page.getByRole("region", { name: "Readings" });
const button = (page: Page, name: string) => page.getByRole("button", { name, exact: true });
const finished = (page: Page) =>
  expect(readings(page).getByRole("status").first()).toHaveText("Finished", { timeout: 20_000 });

async function command(page: Page, name: string | RegExp): Promise<void> {
  await button(page, "File").click();
  await page.getByRole("menuitem", { name }).click();
}

async function expectAccessible(page: Page): Promise<void> {
  // On a phone `innerWidth` grows with the page, so it cannot tell.
  const width = await page.evaluate(() => document.documentElement.scrollWidth);
  expect(width).toBeLessThanOrEqual(page.viewportSize()?.width ?? 0);
  const { violations } = await new AxeBuilder({ page }).analyze();
  expect(violations.map(({ id, nodes }) => [id, nodes.map(({ html }) => html)])).toEqual([]);
}

/** The whole element is on the screen, and nothing covers its middle. */
async function expectVisible(element: Locator): Promise<void> {
  await expect(element).toBeInViewport({ ratio: 0.99 });
}

let problems: string[] = [];

test.beforeEach(async ({ page }) => {
  problems = [];
  page.on("pageerror", (error) => problems.push(error.message));
  page.on("console", (message) => {
    if (message.type() === "error") problems.push(message.text());
  });
  await page.goto("./");
  await page.getByRole("tab", { name: "Netlist" }).click();
});

test.afterEach(() => expect(problems).toEqual([]));

test("Ctrl+Enter runs the netlist and adds no line", async ({ page }) => {
  await paper(page).fill(DIVIDER);
  await paper(page).press("Control+Enter");
  await finished(page);
  await expect(readings(page).getByRole("region", { name: "Operating point" })).toContainText("5.000");
  await expect(page.locator(".cm-line")).toHaveCount(DIVIDER.split("\n").length);
});

test("commands, models and nodes are suggested, and Enter still ends a line", async ({ page }) => {
  await paper(page).fill("Title\n.model fast npn(bf=200)\n");
  await paper(page).press("Control+End");
  await page.keyboard.type(".tra");
  const options = page.getByRole("listbox").getByRole("option");
  await expect(options.first()).toContainText(".tran");
  await expectVisible(page.getByRole("listbox"));
  await page.keyboard.press("Tab");
  // The values are fields of a template.
  await page.keyboard.type("1u");
  await page.keyboard.press("Tab");
  await page.keyboard.type("1m");
  await page.keyboard.press("Enter");
  await page.keyboard.type("Q1 c b 0 fa");
  await expect(options.first()).toContainText("fast");
  await page.keyboard.press("Enter");
  await page.keyboard.type("* end");
  await expect(page.locator(".cm-line")).toHaveText([
    ...["Title", ".model fast npn(bf=200)", ".tran 1u 1m", "Q1 c b 0 fa", "* end"],
  ]);
});

test("the pointer over a command explains it", async ({ page, isMobile }) => {
  test.skip(isMobile, "a phone has no pointer; the line below the editor explains the statement");
  await paper(page).fill(DIVIDER);
  await page.locator(".cm-line").getByText(".op", { exact: true }).hover();
  await expect(page.locator(".cm-tooltip-hover")).toContainText(/operating point/i);
});

test("a message leads to its exact place", async ({ page }) => {
  await paper(page).fill("Mistake\nV1 a 0 1\nR1 a 0 4k7\n.op\n");
  await expect(page.locator(".cm-lintRange-error")).toHaveText("4k7");
  await page.getByRole("list", { name: "Messages" }).getByRole("button", { name: /Line 3/ }).click();
  await expect(paper(page)).toBeFocused();
  await page.keyboard.type("4.7k");
  await expect(page.locator(".cm-line").nth(2)).toHaveText("R1 a 0 4.7k");
  await expect(page.locator(".cm-lintRange-error")).toHaveCount(0);
});

test("a second file works with .include, and its mistakes lead into it", async ({ page }) => {
  await paper(page).fill("Include\nV1 a 0 1\n.include parts.lib\n.op\n");
  await button(page, "New file").click();
  await page.getByLabel("Path for .include").fill("parts.lib");
  await button(page, "OK").click();
  await paper(page).fill("R1 a 0 1x2\n");
  await page.getByRole("tab", { name: "Main file" }).click();
  await expect(page.locator(".cm-line").first()).toHaveText("Include");
  await page.getByRole("list", { name: "Messages" }).getByRole("button", { name: /parts\.lib/ }).click();
  await expect(page.getByRole("tab", { name: /parts\.lib/ })).toHaveAttribute("aria-selected", "true");
  await page.keyboard.type("2k");
  await expect(page.locator(".cm-line").first()).toHaveText("R1 a 0 2k");
  await button(page, "Run").click();
  await finished(page);
  await expect(readings(page)).toContainText("-500.0");
  await command(page, "Remove parts.lib");
  await expect(page.getByRole("list", { name: "Messages" })).toContainText("parts.lib");
});

test("an example opens, runs and explains itself", async ({ page }) => {
  await button(page, "Examples").click();
  const dialog = page.getByRole("dialog");
  await expect(dialog.getByRole("button", { name: /Voltage divider/ })).toBeVisible();
  await expectAccessible(page);
  await dialog.getByPlaceholder("Search").fill("rectifier");
  await expect(dialog.getByRole("button", { name: /Voltage divider/ })).toBeHidden();
  await dialog.getByRole("button", { name: /Half-wave rectifier/ }).click();
  await expect(dialog).toBeHidden();
  await finished(page);
  await expect(page.locator(".cm-line").first()).toContainText("rectifier");
});

test("find and replace changes all matches", async ({ page }) => {
  await paper(page).fill(DIVIDER);
  await command(page, /Find and replace/);
  await page.getByPlaceholder("Find").fill("out");
  await page.getByPlaceholder("Replace").fill("mid");
  await button(page, "Replace all").click();
  await expectAccessible(page);
  await expect(page.locator(".cm-line").nth(2)).toHaveText("R1 in mid 1k");
  await expect(page.locator(".cm-line").nth(3)).toHaveText("R2 mid 0 1k");
});

test("a subcircuit folds", async ({ page }) => {
  await paper(page).fill("Fold\n.subckt half in out\nR1 in out 1k\nR2 out 0 1k\n.ends\nV1 a 0 1\n");
  await page.getByTitle("Fold", { exact: true }).click();
  await expect(page.locator(".cm-content")).not.toContainText("R2 out 0 1k");
  await expect(page.locator(".cm-content")).toContainText("V1 a 0 1");
});

test("a netlist survives a reload", async ({ page }) => {
  await paper(page).fill("My amplifier\nR1 a 0 1k\n");
  await expect(page.getByText("Kept in this browser")).toBeVisible();
  await page.reload();
  await page.getByRole("tab", { name: "Netlist" }).click();
  await expect(page.getByText(/My amplifier/)).toBeVisible();
  await expectAccessible(page);
  await button(page, "Restore").click();
  await expect(page.locator(".cm-line").first()).toHaveText("My amplifier");
});

test("files are opened, dropped and saved", async ({ page }) => {
  await page.getByLabel("Files", { exact: true }).and(page.locator("input")).setInputFiles({
    name: "divider.cir",
    mimeType: "text/plain",
    buffer: Buffer.from(DIVIDER.replaceAll("\n", "\r\n")),
  });
  await expect(page.locator(".cm-line").first()).toHaveText("Divider");

  const data = await page.evaluateHandle(() => {
    const transfer = new DataTransfer();
    transfer.items.add(new File([".model fast npn(bf=200)\n"], "fast.lib"));
    return transfer;
  });
  await page.locator(".cm-content").dispatchEvent("drop", { dataTransfer: data });
  await expect(page.getByRole("tab", { name: "fast.lib" })).toHaveAttribute("aria-selected", "true");
  await expect(page.locator(".cm-line").first()).toHaveText(".model fast npn(bf=200)");

  await page.getByRole("tab", { name: "Main file" }).click();
  const saved = page.waitForEvent("download");
  await command(page, "Save divider.cir");
  const download = await saved;
  expect(download.suggestedFilename()).toBe("divider.cir");
  expect(await readFile(await download.path(), "utf8")).toBe(DIVIDER);
});

test("results are saved as CSV", async ({ page }) => {
  await paper(page).fill("RC\nV1 a 0 sin(0 1 1k)\nR1 a b 1k\nC1 b 0 1u\n.tran 10u 1m\n.four 1k v(b)\n");
  await button(page, "Run").click();
  await finished(page);
  await expect(readings(page).getByRole("table").first()).toBeVisible();
  await expectAccessible(page);
  const saved = page.waitForEvent("download");
  await button(page, "Save as CSV").click();
  const lines = (await readFile(await (await saved).path(), "utf8")).trim().split("\n");
  expect(lines[0]).toMatch(/time/);
  expect(lines.length).toBeGreaterThan(50);
});

test("the menu works from the keyboard", async ({ page }) => {
  await button(page, "File").focus();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("menuitem").first()).toBeFocused();
  await expectVisible(page.getByRole("menu"));
  await expectAccessible(page);
  await page.keyboard.press("ArrowDown");
  await expect(page.getByRole("menuitem").nth(1)).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(button(page, "File")).toBeFocused();
});
