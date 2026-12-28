/** Sliders for values, with the circuit running while they move. */

import { expect, type Page, test } from "@playwright/test";
import { expectGoodPage, lamp, netlist, open, readings, scope, show, showCommands } from "./helpers";

const sheet = (page: Page) => page.getByRole("application", { name: "Drawing" });
const panel = (page: Page) => page.getByRole("region", { name: "Sliders" });
const slider = (page: Page, name: string) => panel(page).getByRole("slider", { name });

/** Gives the capacitor of the first drawing a slider, by keyboard. */
async function addSlider(page: Page): Promise<void> {
  await expect(readings(page)).toContainText("470.4 µ");
  await show(page, "Schematic");
  await sheet(page).focus();
  const button = page.getByRole("button", { name: "Slider for Capacitance" });
  for (let step = 0; step < 12 && !(await button.isVisible()); step++) {
    await page.keyboard.press(".");
    await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
  }
  await button.focus();
  await page.keyboard.press("Enter");
  await expect(button).toHaveAttribute("aria-pressed", "true");
}

test("a slider works by keyboard, and the netlist follows", async ({ page }) => {
  const check = await open(page);
  await addSlider(page);
  const range = slider(page, "C1, Capacitance");
  await expect(range).toHaveAttribute("aria-valuetext", "470 nF");
  await range.focus();
  await page.keyboard.press("Home");
  await expect(range).toHaveAttribute("aria-valuetext", "47 nF");
  await expect(readings(page)).toContainText(/4[67]\.\d+ µ/);
  await expect(lamp(page)).toHaveText(/^Finished in/);
  expect(await netlist(page)).toContain("C1 out 0 47n");
  await expectGoodPage(page);
  await panel(page).getByRole("button", { name: "Range of C1, Capacitance" }).click();
  await expect(panel(page).getByRole("textbox", { name: "From" })).toHaveValue("47n");
  await expectGoodPage(page);
  check();
});

test("waveforms follow the pointer without a blank screen, and one undo goes back", async ({ page }) => {
  const check = await open(page);
  await addSlider(page);
  await show(page, "Oscilloscope");
  const range = slider(page, "C1, Capacitance");
  const box = (await range.boundingBox())!;
  const text = scope(page).locator(".scope-values");
  await page.evaluate(() => {
    const seen = { blanks: 0, lamps: new Set<string>() };
    Object.assign(window, { seen });
    const look = () => {
      if (document.querySelector<HTMLCanvasElement>(".scope-screen canvas")!.hidden) seen.blanks++;
      seen.lamps.add(document.querySelector(".tools .lamp")!.textContent!);
    };
    new MutationObserver(look).observe(document.body, { subtree: true, childList: true, attributes: true, characterData: true });
  });
  const middle = box.y + box.height / 2;
  await page.mouse.move(box.x + box.width / 2, middle);
  await page.mouse.down();
  for (let share = 0.5; share > 0.1; share -= 0.02) await page.mouse.move(box.x + box.width * share, middle);
  const seen = await page.evaluate(() => {
    const { blanks, lamps } = (window as unknown as { seen: { blanks: number; lamps: Set<string> } }).seen;
    return { blanks, lamps: [...lamps] };
  });
  expect(seen.blanks).toBe(0);
  expect(seen.lamps).not.toContain("Running");
  await page.mouse.up();
  await expect(lamp(page)).toHaveText(/^Finished in/);
  await expect(readings(page)).not.toContainText("470.4 µ");
  await expect(text).toContainText("Peak to peak");
  await show(page, "Schematic");
  await sheet(page).focus();
  await page.keyboard.press("Control+z");
  await expect(range).toHaveAttribute("aria-valuetext", "470 nF");
  await expect(readings(page)).toContainText("470.4 µ");
  check();
});

test("sliders are part of a copied link", async ({ page, context }) => {
  await context.grantPermissions(["clipboard-read", "clipboard-write"]);
  await open(page);
  await addSlider(page);
  await slider(page, "C1").focus();
  await page.keyboard.press("End");
  await expect(lamp(page)).toHaveText(/^Finished in/);
  await page.evaluate(() => document.querySelector<HTMLElement>(".tools")!.scrollIntoView());
  await copyLink(page);
  const address = await page.evaluate(() => navigator.clipboard.readText());
  const other = await context.newPage();
  await other.goto(address);
  await expect(slider(other, "C1, Capacitance")).toHaveAttribute("aria-valuetext", /4\.7 µF/);
});

async function copyLink(page: Page): Promise<void> {
  await showCommands(page);
  await page.getByRole("button", { name: "Copy link" }).click();
  await expect(page.locator(".tools-notice")).not.toBeEmpty();
}

test("a kept run is compared with one of another value", async ({ page }) => {
  const check = await open(page);
  await addSlider(page);
  await show(page, "Oscilloscope");
  const view = scope(page);
  await slider(page, "C1").focus();
  await page.keyboard.press("End");
  await expect(readings(page)).not.toContainText("470.4 µ");
  await view.getByRole("button", { name: "Keep", exact: true }).click();
  await view.getByRole("button", { name: "Cursors" }).click();
  await slider(page, "C1").focus();
  await page.keyboard.press("Home");
  await expect(view.getByRole("textbox", { name: "Name of the kept curves" })).toHaveValue("C1 4.7u");
  await expect(view.locator(".scope-values")).toContainText("v(out), C1 4.7u");
  await expect(view.locator(".scope-values")).toContainText("v(out), difference");
  await expect(view.getByRole("img")).toHaveAttribute("aria-label", /compared with C1 4.7u/);
  await expectGoodPage(page);
  await view.getByRole("button", { name: "AC", exact: true }).click();
  await expect(view.getByRole("img")).toHaveAttribute("aria-label", /AC, Bode.*compared with/);
  await view.getByRole("button", { name: "Drop the kept curves" }).click();
  await expect(view.getByRole("img")).not.toHaveAttribute("aria-label", /compared/);
  check();
});
