import { defineConfig, devices } from "@playwright/test";

// UI tests against the Vite dev server, with the Tauri IPC replaced by e2e/tauri-mock.ts.
// They cover only what depends on the UI: keyboard, focus and what is shown (AGENTS.md › Tests).
export default defineConfig({
  testDir: "e2e",
  testMatch: "*.spec.ts",
  forbidOnly: !!process.env.CI,
  reporter: process.env.CI ? "github" : "list",
  use: { baseURL: "http://localhost:1420", ...devices["Desktop Chrome"], viewport: { width: 1200, height: 800 } },
  webServer: { command: "npm run dev", url: "http://localhost:1420", reuseExistingServer: !process.env.CI },
});
