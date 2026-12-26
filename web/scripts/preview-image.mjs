// Makes public/preview.png, which other sites show beside a link, from the page itself:
//   npm run build && npm run preview, and then npm run preview-image [address]
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "@playwright/test";

const web = dirname(dirname(fileURLToPath(import.meta.url)));
const address = process.argv[2] ?? "http://localhost:4173/ohmic/";

/** The instrument alone, without what only makes sense when it can be pressed. */
const STYLE = `
  .bar, .chapter, .foot, .noscript, .instrument-doors, .instrument-status, .instrument-choice { display: none !important; }
  .site { max-width: none; padding: 0; }
  .instrument { grid-template-columns: 690px 1fr; grid-template-rows: 1fr; width: 1200px; height: 630px; padding: 30px 40px 22px; border-radius: 0; }
  .instrument .tube-glass { aspect-ratio: auto; height: 502px; }
  .instrument-plate h1 { font-size: 128px; }
  .instrument-plate p { font-size: 24px; line-height: 1.3; }
`;

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1200, height: 630 }, reducedMotion: "reduce" });
await page.goto(address);
await page.addStyleTag({ content: STYLE });
await page.locator(".instrument-plate p").evaluate((text) => {
  text.textContent = "A SPICE circuit simulator written in Rust. Try it in the browser.";
});
await page.locator('.instrument .lamp[data-state="live"]').waitFor({ state: "attached" });
await page.waitForTimeout(500);
await page.screenshot({ path: join(web, "public/preview.png") });
await browser.close();
