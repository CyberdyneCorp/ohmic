import { defineConfig, devices } from "@playwright/test";

const port = Number(process.env["PORT"] ?? 4173);
const { defaultBrowserType: _browser, ...phone } = devices["iPhone 13"];

/** Tests of the finished site: run `npm run build` first. */
export default defineConfig({
  testDir: "tests/e2e",
  fullyParallel: true,
  forbidOnly: Boolean(process.env["CI"]),
  workers: 2,
  // A busy machine needs seconds to load the simulator. Tests that pass do not wait for these limits.
  timeout: 90_000,
  expect: { timeout: 20_000 },
  reporter: "list",
  use: { baseURL: `http://localhost:${port}/ohmic/`, trace: "retain-on-failure" },
  webServer: {
    command: `npm run preview -- --port ${port} --strictPort`,
    url: `http://localhost:${port}/ohmic/`,
    reuseExistingServer: false,
  },
  projects: [
    { name: "desktop", use: { ...devices["Desktop Chrome"] } },
    { name: "dark", use: { ...devices["Desktop Chrome"], colorScheme: "dark" } },
    { name: "phone", use: { ...phone, browserName: "chromium" } },
  ],
});
