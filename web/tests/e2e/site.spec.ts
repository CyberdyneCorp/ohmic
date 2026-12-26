import AxeBuilder from "@axe-core/playwright";
import { expect, type Page, test } from "@playwright/test";

/** Fails on errors in the page and on requests to other servers. */
async function open(page: Page): Promise<() => void> {
  const problems: string[] = [];
  page.on("pageerror", (error) => problems.push(error.message));
  page.on("console", (message) => {
    if (message.type() === "error") problems.push(message.text());
  });
  page.on("request", (request) => {
    const { protocol, hostname, pathname } = new URL(request.url());
    if (!protocol.startsWith("http")) return;
    if (hostname !== "localhost" || !pathname.startsWith("/ohmic/")) problems.push(request.url());
  });
  await page.goto("./");
  return () => expect(problems).toEqual([]);
}

async function setNetlist(page: Page, text: string): Promise<void> {
  await page.getByRole("tab", { name: "Netlist" }).click();
  await page.getByRole("textbox", { name: "Netlist" }).fill(text);
}

const run = (page: Page) => page.getByRole("button", { name: "Run", exact: true }).click();
const status = (page: Page) => page.getByRole("region", { name: "Readings" }).getByRole("status");

test("a circuit is simulated in the page", async ({ page }) => {
  const check = await open(page);
  await page.getByRole("tab", { name: "Netlist" }).click();
  await run(page);
  await expect(status(page)).toHaveText("Finished");
  await expect(page.getByRole("region", { name: "Readings" })).toContainText("peak");
  await expect(page.getByRole("region", { name: "Oscilloscope" })).toContainText("v(out)");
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
  await run(page);
  await expect(status(page)).toHaveText("Running");
  await page.getByRole("button", { name: "Stop" }).click();
  await expect(status(page)).toHaveText("Stopped");
  await setNetlist(page, "Short\nV1 a 0 1\nR1 a 0 1k\n.op\n");
  await run(page);
  await expect(status(page)).toHaveText("Finished");
  check();
});

test("the page fits its width and passes the accessibility rules", async ({ page }) => {
  await open(page);
  await page.getByRole("tab", { name: "Netlist" }).click();
  await run(page);
  await expect(status(page)).toHaveText("Finished");
  // On a phone `innerWidth` grows with the page, so it cannot tell.
  const width = await page.evaluate(() => document.documentElement.scrollWidth);
  expect(width).toBeLessThanOrEqual(page.viewportSize()?.width ?? 0);
  const { violations } = await new AxeBuilder({ page }).analyze();
  expect(violations.map(({ id, nodes }) => [id, nodes.map(({ html }) => html)])).toEqual([]);
});
