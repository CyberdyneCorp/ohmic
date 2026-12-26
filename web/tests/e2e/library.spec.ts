/** The page that the documentation shows how to make, from the text of the documentation. */

import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, type Page, test } from "@playwright/test";
import { codeBlocks } from "../../scripts/docs/programs";

const web = join(dirname(fileURLToPath(import.meta.url)), "../..");
const blocks = codeBlocks(readFileSync(join(web, "../docs/library/web-pages.md"), "utf8"));

function block(language: string, holds: string): string {
  const found = blocks.filter((one) => one.language === language && one.text.includes(holds));
  if (found.length !== 1) throw new Error(`${found.length} blocks of ${language} have ${holds}`);
  return found[0]?.text ?? "";
}

/** Serves the four files as a folder of the site under test. */
async function serve(page: Page): Promise<void> {
  const module = (name: string) => readFileSync(join(web, "src/wasm", name));
  const files: Record<string, [type: string, body: string | Buffer]> = {
    "": ["text/html", block("html", "<!doctype html>")],
    "worker.js": ["text/javascript", block("js", "onmessage")],
    "ohmic_wasm.js": ["text/javascript", module("ohmic_wasm.js")],
    "ohmic_wasm_bg.wasm": ["application/wasm", module("ohmic_wasm_bg.wasm")],
  };
  // The context, because requests of a worker do not pass the routes of its page.
  await page.context().route("**/own-page/*", (route) => {
    const file = files[new URL(route.request().url()).pathname.split("/").at(-1) ?? ""];
    return file ? route.fulfill({ contentType: file[0], body: file[1] }) : route.fulfill({ status: 404 });
  });
}

test("the page of the documentation works", async ({ page }) => {
  const problems: string[] = [];
  page.on("pageerror", ({ message }) => problems.push(message));
  await serve(page);
  await page.goto("own-page/");
  await expect(page.getByRole("status")).toHaveText("0.632 V after 1 ms");
  const curve = page.locator("polyline");
  const points = async () => ((await curve.getAttribute("points")) ?? "").split(" ").length;
  await expect.poll(points).toBeGreaterThan(100);
  await page.getByLabel("Resistance").fill("2000");
  await page.getByLabel("Resistance").press("Enter");
  await expect(page.getByRole("status")).toHaveText("0.393 V after 1 ms");
  expect(problems).toEqual([]);
});
