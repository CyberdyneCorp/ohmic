import { expect, type Page, test } from "@playwright/test";
import { expectGoodPage, netlist, open, run, scope, show, status } from "./helpers";

const circuit = (page: Page, index = 0) => page.locator("[data-circuit]").nth(index);
const button = (page: Page, name: string, index = 0) => circuit(page, index).getByRole("button", { name });

test("a circuit in the text runs, also after a change", async ({ page }) => {
  const check = await open(page, "docs/");
  await button(page, "Run").click();
  await expect(circuit(page).getByText("Finished")).toBeVisible();
  await expect(circuit(page).getByRole("row", { name: /v\(out\)/ })).toContainText("3.000 V");
  await button(page, "Change").click();
  const field = circuit(page).getByRole("textbox");
  await field.fill((await field.inputValue()).replace("   9", "   18"));
  await field.press("ControlOrMeta+Enter");
  await expect(circuit(page).getByRole("row", { name: /v\(out\)/ })).toContainText("6.000 V");
  await button(page, "Undo changes").click();
  await expect(circuit(page).locator("pre")).toContainText("R1 in  out 2k");
  await expectGoodPage(page);
  check();
});

test("waveforms are drawn and described", async ({ page }) => {
  const check = await open(page, "docs/tutorial/rc-and-rlc/");
  await button(page, "Run").click();
  await expect(circuit(page).getByRole("img", { name: /^tran, 0 s|^tran, .*v\(out\) from/ })).toBeVisible();
  await expect(circuit(page).getByRole("row", { name: /one/ })).toContainText("3.160");
  await expectGoodPage(page);
  check();
});

test("a mistake is told", async ({ page }) => {
  await open(page, "docs/");
  await button(page, "Change").click();
  await circuit(page).getByRole("textbox").fill("t\nR1 a 0 oops\n.op");
  await button(page, "Run").click();
  await expect(circuit(page).locator(".error")).toContainText("oops");
});

test("a long simulation can be stopped", async ({ page }) => {
  await open(page, "docs/");
  await button(page, "Change").click();
  await circuit(page).getByRole("textbox").fill("t\nV1 a 0 sin(0 1 1k)\nR1 a 0 1\nC1 a 0 1n\n.tran 1n 100 0 1n");
  await button(page, "Run").click();
  await button(page, "Stop").click();
  await expect(circuit(page).getByText("Stopped")).toBeVisible();
  await expect(button(page, "Run")).toBeVisible();
});

test("the simulator loads only when a circuit runs", async ({ page }) => {
  const files: string[] = [];
  page.on("request", (request) => files.push(request.url()));
  await open(page, "docs/tutorial/first-circuit/");
  await expect(button(page, "Run")).toBeVisible();
  expect(files.filter((file) => /\.wasm|worker|bench/.test(file))).toEqual([]);
});

test("a circuit opens in the simulator, as written and as changed", async ({ page }) => {
  await open(page, "docs/");
  const link = circuit(page).getByRole("link", { name: "Open in the simulator" });
  await link.click();
  await expect(status(page)).toHaveText("Finished");
  await show(page, "Netlist");
  expect(await netlist(page)).toContain("R1 in  out 2k");
  await page.goBack();
  await button(page, "Change").click();
  await circuit(page).getByRole("textbox").fill("Changed\nV1 a 0 1\nR1 a 0 7k\n.op");
  await link.click();
  await expect(status(page)).toHaveText("Finished");
  await show(page, "Netlist");
  expect(await netlist(page)).toContain("R1 a 0 7k");
});

/** Digits that do not compress, so that no address can hold them. */
const LONG = `Long\n${Array.from({ length: 1500 }, (_, i) => `* ${Math.sin(i)}`).join("\n")}\nV1 a 0 1\nR1 a 0 7k\n.op`;

test("a file beside a netlist can be changed, and goes along to the simulator", async ({ page }) => {
  const check = await open(page, "docs/tutorial/verilog-ams/first-module/");
  const file = page.locator("[data-file='resistor.va']");
  await button(page, "Run").click();
  await expect(circuit(page).getByRole("row", { name: /v\(out\)/ })).toContainText("3.000 V");
  await file.getByRole("button", { name: "Change" }).click();
  const field = file.getByRole("textbox", { name: "File resistor.va" });
  await field.fill((await field.inputValue()).replace("V(p, n) / r", "V(p, n) / (2 * r)"));
  await field.press("ControlOrMeta+Enter");
  await expect(circuit(page).getByRole("row", { name: /v\(out\)/ })).toContainText("4.500 V");
  await expectGoodPage(page);
  await circuit(page).getByRole("link", { name: "Open in the simulator" }).click();
  await expect(status(page)).toHaveText("Finished");
  // A narrow page turns to the results once, which may be after the first click.
  await expect(async () => {
    await show(page, "Netlist");
    await page.getByRole("tab", { name: "resistor.va" }).click({ timeout: 1000 });
    expect(await netlist(page)).toContain("V(p, n) / (2 * r)");
  }).toPass();
  check();
});

test("the converter of the course shows its buses in the simulator", async ({ page }) => {
  const check = await open(page, "docs/tutorial/verilog-ams/converter/");
  await circuit(page).getByRole("link", { name: "Open in the simulator" }).click();
  await expect(status(page)).toHaveText("Finished", { timeout: 30_000 });
  await show(page, "Oscilloscope");
  await expect(scope(page).locator("canvas")).toHaveAttribute("aria-label", /n2\.trial.*n2\.code|n2\.code.*n2\.trial/);
  const codes = scope(page).getByRole("group", { name: "Values of n2.code on the screen" });
  await scope(page).getByRole("combobox", { name: "Values of n2.code" }).selectOption("unsigned");
  await expect(codes.getByRole("row").nth(2)).toContainText("1");
  check();
});

test("a circuit too long for an address opens too", async ({ page }) => {
  const check = await open(page, "docs/");
  await button(page, "Change").click();
  await circuit(page).getByRole("textbox").fill(LONG);
  await circuit(page).getByRole("link", { name: "Open in the simulator" }).click();
  await expect(page.locator(".tools-notice")).toContainText("came from the documentation");
  await show(page, "Netlist");
  await expect(page.locator(".cm-line").first()).toHaveText("Long");
  await run(page);
  await expect(status(page)).toHaveText("Finished");
  expect(await page.evaluate(() => localStorage.getItem("ohmic.handed-over"))).toBeNull();
  check();
});

test("a circuit that cannot be opened says why", async ({ page }) => {
  await page.addInitScript(() => {
    Storage.prototype.setItem = () => {
      throw new Error("full");
    };
  });
  await open(page, "docs/");
  await button(page, "Change").click();
  await circuit(page).getByRole("textbox").fill(LONG);
  await circuit(page).getByRole("link", { name: "Open in the simulator" }).click();
  await expect(circuit(page).getByRole("status")).toContainText("too long for a link");
  await expectGoodPage(page);
});

test("a changed circuit without a connection says so", async ({ page }) => {
  await page.route(/\/assets\/link-[^/]*\.js$/, (route) => route.abort());
  await open(page, "docs/");
  await button(page, "Change").click();
  await circuit(page).getByRole("textbox").fill("t\nV1 a 0 1\nR1 a 0 7k\n.op");
  await circuit(page).getByRole("link", { name: "Open in the simulator" }).click();
  await expect(circuit(page).getByRole("status")).toContainText("Check the connection");
});

test("every circuit of the tutorial runs, and those made to fail say why", async ({ page, isMobile }) => {
  test.skip(isMobile, "the same scripts as on a large screen");
  test.setTimeout(240_000);
  const check = await open(page, "docs/tutorial/");
  const links = page.locator("article ol li > a:first-child, article ol li > p > a:first-child");
  const lessons = await links.evaluateAll((all) => all.map((link) => (link as HTMLAnchorElement).href));
  expect(lessons.length).toBe(40);
  const failed: string[] = [];
  for (const address of lessons) {
    await page.goto(address);
    for (const answer of await page.locator("article details > summary").all()) await answer.click();
    for (const [index, figure] of (await page.locator("[data-circuit]").all()).entries()) {
      await button(page, "Run", index).click();
      await expect(button(page, "Run", index)).toBeVisible({ timeout: 30_000 });
      const status = await figure.locator(".readings [role=status]").textContent();
      if (status !== "Finished") failed.push(address.split("/").at(-2) ?? "");
    }
  }
  expect(failed).toEqual([
    ...["trouble", "trouble", "trouble", "trouble", "dialects", "first-module", "failing-models"],
    ...["mixed-modules", "mixed-faults", "mixed-faults", "mixed-faults"],
  ]);
  check();
});

test("the search finds a heading by keyboard alone", async ({ page }) => {
  const check = await open(page, "docs/");
  await page.keyboard.press("/");
  const dialog = page.getByRole("dialog", { name: "Search the documentation" });
  await dialog.getByRole("searchbox").fill("junction diode");
  await expect(dialog.getByRole("status")).toContainText("place");
  await expectGoodPage(page);
  await page.keyboard.press("ArrowDown");
  await expect(dialog.getByRole("link").first()).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(page).toHaveURL(/docs\/reference\/models\/#junction-diode$/);
  await expect(page.getByRole("heading", { name: "Junction diode" })).toBeInViewport();
  check();
});

test("lists fold up where there is no room", async ({ page, isMobile }) => {
  await open(page, "docs/guide/netlist/");
  const pages = page.getByRole("navigation", { name: "Documentation" });
  await expect(pages).toBeVisible({ visible: !isMobile });
  if (isMobile) await page.getByText("All pages").click();
  await pages.getByRole("link", { name: "Getting started" }).click();
  await expect(page.getByRole("heading", { level: 1, name: "Getting started" })).toBeVisible();
});

test("without scripts the text, the lists and the links are there", async ({ browser, baseURL }) => {
  const context = await browser.newContext({ javaScriptEnabled: false, ...(baseURL ? { baseURL } : {}) });
  const page = await context.newPage();
  await page.goto("docs/tutorial/first-circuit/");
  await expect(page.getByRole("heading", { name: "Line by line" })).toBeVisible();
  await expect(page.getByRole("img", { name: /^A 9 V source/ })).toBeVisible();
  await page.getByText("Answer", { exact: true }).click();
  await expect(page.getByText("It falls to 2.25 V.")).toBeVisible();
  await expect(page.getByRole("navigation", { name: "Documentation" })).toBeVisible();
  await expect(page.getByRole("link", { name: "Open in the simulator" }).first()).toBeVisible();
  await expect(page.getByRole("button")).toHaveCount(0);
  await context.close();
});

test("the main page leads to the documentation, and back", async ({ page }) => {
  const check = await open(page, "./");
  await page.locator(".bar").getByRole("link", { name: "Docs" }).click();
  await expect(page.getByRole("heading", { level: 1, name: "Ohmic documentation" })).toBeVisible();
  await page.locator(".bar").getByRole("link", { name: "Ohmic", exact: true }).click();
  await expect(page.getByRole("heading", { level: 1, name: "Ohmic" })).toBeVisible();
  check();
});

test("every page is accessible and fits, and its links answer", async ({ page, request }) => {
  test.setTimeout(360_000);
  const check = await open(page, "docs/");
  const links = page.locator(".docs-menu a");
  const pages = await links.evaluateAll((all) => all.map((link) => (link as HTMLAnchorElement).href));
  expect(pages.length).toBeGreaterThan(25);
  const seen = new Set<string>();
  for (const address of pages) {
    await page.goto(address);
    await expectGoodPage(page);
    const found = await page.locator("a[href]").evaluateAll((all) => all.map((a) => (a as HTMLAnchorElement).href));
    for (const href of found) seen.add(href.split("#")[0] ?? "");
  }
  // `npm run api` adds these later, and checks them.
  const own = [...seen].filter((href) => href.includes("localhost") && !href.includes("/ohmic/api/"));
  for (const href of own) expect((await request.get(href)).status(), href).toBe(200);
  check();
});
