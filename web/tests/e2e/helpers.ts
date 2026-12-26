import AxeBuilder from "@axe-core/playwright";
import { expect, type Page } from "@playwright/test";

/** Fails on errors in the page and on requests to other servers. */
export async function open(page: Page, address = "./#/simulator"): Promise<() => void> {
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
  await page.goto(address);
  return () => expect(problems).toEqual([]);
}

/** In a narrow window, tabs show one part at a time. */
export async function show(page: Page, part: string): Promise<void> {
  await expect(page.getByRole("button", { name: "Run the circuit" })).toBeEnabled();
  const tab = page.getByRole("tab", { name: part });
  if (await tab.isVisible()) await tab.click();
}

export async function setNetlist(page: Page, text: string): Promise<void> {
  await show(page, "Netlist");
  await page.getByRole("textbox", { name: "Netlist" }).fill(text);
}

export const run = (page: Page) => page.getByRole("button", { name: "Run the circuit" }).click();
export const readings = (page: Page) => page.locator(".readings");
export const status = (page: Page) => readings(page).locator("[role=status]");

/** Nothing sticks out sideways, and axe finds nothing. */
export async function expectGoodPage(page: Page): Promise<void> {
  // On a phone `innerWidth` grows with the page, so it cannot tell.
  const width = await page.evaluate(() => document.documentElement.scrollWidth);
  expect(width).toBeLessThanOrEqual(page.viewportSize()?.width ?? 0);
  const { violations } = await new AxeBuilder({ page }).analyze();
  expect(violations.map(({ id, nodes }) => [id, nodes.map(({ html }) => html)])).toEqual([]);
}
