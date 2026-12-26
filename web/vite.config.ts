import { defineConfig } from "vite";
import { BASE } from "./scripts/docs/address.ts";
import { docsPlugin } from "./scripts/docs/plugin.ts";
import { pagePlugin } from "./scripts/page.ts";

export default defineConfig({
  base: BASE,
  plugins: [pagePlugin(), docsPlugin()],
  // The examples of the repository are beside this folder.
  server: { fs: { allow: [".."] } },
  build: {
    target: ["chrome111", "edge111", "firefox114", "safari16.4"],
    // Everything stays a file of its own, so that a strict content policy works.
    assetsInlineLimit: 0,
    // GitHub Pages shows 404.html for every address without a file. `docsPlugin` adds its pages.
    rolldownOptions: { input: ["index.html", "404.html"] },
  },
  worker: { format: "es" },
});
