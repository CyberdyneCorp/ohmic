import { defineConfig } from "vite";

export default defineConfig({
  // GitHub Pages serves the site from a folder with the name of the repository.
  base: "/ohmic/",
  build: {
    target: ["chrome111", "edge111", "firefox114", "safari16.4"],
    // Everything stays a file of its own, so that a strict content policy works.
    assetsInlineLimit: 0,
  },
  worker: { format: "es" },
  // The examples come from the folder of that name in the repository.
  server: { fs: { allow: [".", "../examples"] } },
});
