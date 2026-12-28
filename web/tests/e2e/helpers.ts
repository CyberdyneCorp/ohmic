import AxeBuilder from "@axe-core/playwright";
import { expect, type Page } from "@playwright/test";

/** Fails on errors and warnings in the page and on requests to other servers. */
export async function open(page: Page, address = "./#/simulator"): Promise<() => void> {
  const problems: string[] = [];
  page.on("pageerror", (error) => problems.push(error.message));
  page.on("console", (message) => {
    if (["error", "warning"].includes(message.type())) problems.push(message.text());
  });
  page.on("request", (request) => {
    const { protocol, hostname, pathname } = new URL(request.url());
    if (!protocol.startsWith("http")) return;
    if (hostname !== "localhost" || !pathname.startsWith("/ohmic/")) problems.push(request.url());
  });
  await page.goto(address);
  return () => expect(problems).toEqual([]);
}

/** Brings a part into view: tabs in a narrow window, panes that open in a wide one. */
export async function show(page: Page, part: string): Promise<void> {
  await loaded(page);
  const tab = page.getByRole("tab", { name: part, exact: true });
  if (await tab.isVisible()) return tab.click();
  const pane = page.locator(".pane-fold").getByText(part, { exact: true });
  if ((await pane.getAttribute("aria-expanded")) === "false") await pane.click();
}

/** The first circuit is there and its simulation is over. */
export async function loaded(page: Page): Promise<void> {
  await expect(page.getByRole("button", { name: "Run the circuit" })).toBeEnabled();
  await expect(page.locator(".tools .lamp")).not.toHaveText("Loading");
  await expect(page.locator(".sch-part, .cm-line:not(:empty)").first()).toBeAttached();
}

/** The netlist as text. Lines outside the window are not in the page, so it has to be short. */
export async function netlist(page: Page): Promise<string> {
  const lines = await page.locator(".cm-line").allTextContents();
  return lines.join("\n");
}

/** Opens an example of the tool bar. */
export async function openExample(page: Page, name: string): Promise<void> {
  await loaded(page);
  await page.locator(".tools").getByRole("button", { name: "Examples" }).click();
  await page.getByRole("dialog", { name: "Examples" }).getByRole("button", { name }).first().click();
}

export async function setNetlist(page: Page, text: string): Promise<void> {
  await show(page, "Netlist");
  await write(page, text);
}

/**
 * Replaces the open file as a person does. `fill` selects behind the back of the
 * editor, which may draw its own selection again before the text arrives.
 */
export async function write(page: Page, text: string): Promise<void> {
  await page.getByRole("textbox", { name: "Netlist" }).focus();
  await page.keyboard.press("ControlOrMeta+a");
  await page.keyboard.insertText(text);
}

export const run = (page: Page) => page.getByRole("button", { name: "Run the circuit" }).click();

/**
 * Runs what was just written. The button may turn into Stop under the pointer, because a
 * change also runs by itself; the keys always start.
 */
export async function runWritten(page: Page): Promise<void> {
  await page.getByRole("textbox", { name: "Netlist" }).press("ControlOrMeta+Enter");
}

/** A phone has the commands that are not so frequent behind a button. */
export async function showCommands(page: Page): Promise<void> {
  const more = page.getByRole("button", { name: "More" });
  if ((await more.isVisible()) && (await more.getAttribute("aria-expanded")) === "false") await more.click();
}

export const lamp = (page: Page) => page.locator(".tools .lamp");
export const scope = (page: Page) => page.locator('[data-pane="scope"]');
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
