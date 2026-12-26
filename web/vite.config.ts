import { defineConfig } from "vite";
import { pagePlugin } from "./scripts/page.ts";

export default defineConfig({
  // GitHub Pages serves the site from a folder with the name of the repository.
  base: "/ohmic/",
  plugins: [pagePlugin()],
  // The examples of the repository are beside this folder.
  server: { fs: { allow: [".."] } },
  build: {
    target: ["chrome111", "edge111", "firefox114", "safari16.4"],
    // Everything stays a file of its own, so that a strict content policy works.
    assetsInlineLimit: 0,
    // GitHub Pages shows 404.html for every address without a file.
    rolldownOptions: { input: ["index.html", "404.html"] },
  },
  worker: { format: "es" },
});
