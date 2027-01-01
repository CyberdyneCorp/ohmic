import { defineConfig } from "vitest/config";

export default defineConfig({
  test: {
    projects: [
      {
        test: {
          name: "unit",
          include: ["src/**/*.test.ts"],
          // Tests of parts that touch the page need a document.
          environment: "happy-dom",
          // Some go through every example, which takes seconds on a busy machine.
          testTimeout: 60_000,
        },
      },
      {
        // Needs the WebAssembly file and cargo: `npm run test:wasm`.
        test: {
          name: "wasm",
          include: ["tests/wasm/**/*.test.ts"],
          environment: "node",
          globalSetup: "tests/wasm/build-program.ts",
          testTimeout: 300_000,
          hookTimeout: 600_000,
          fileParallelism: false,
        },
      },
    ],
  },
});
