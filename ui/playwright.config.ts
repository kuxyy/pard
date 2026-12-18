import { defineConfig, devices } from "@playwright/test";

// UI tests against the Vite dev server, with the Tauri IPC replaced by e2e/tauri-mock.ts.
// They cover only what depends on the UI: keyboard, focus and what is shown (AGENTS.md › Tests).
// Their own port, never a server already running: `tauri dev` holds 1420, and another worktree's
// server on the same port would be tested silently instead of this one. Parallel runs set E2E_PORT.
const port = Number(process.env.E2E_PORT ?? 1430);
const url = `http://localhost:${port}`;

export default defineConfig({
  testDir: "e2e",
  forbidOnly: !!process.env.CI,
  reporter: process.env.CI ? "github" : "list",
  use: { baseURL: url, ...devices["Desktop Chrome"], viewport: { width: 1200, height: 800 } },
  projects: [
    // The Tauri window on Linux is WebKitGTK: the font check runs in WebKit too, and only that spec.
    { name: "webkit", testMatch: "fonts.spec.ts", use: { ...devices["Desktop Safari"], viewport: { width: 1200, height: 800 } } },
    { name: "ui", testMatch: "*.spec.ts", testIgnore: "perf.spec.ts" },
    // Timing-budget tests run after `ui` finishes, in a single file with serial execution, so
    // parallel browser workers never contend for CPU or Vite during measurements (issue #25).
    { name: "perf", testMatch: "perf.spec.ts", dependencies: ["ui"], fullyParallel: false },
  ],
  // `--bypass-lock` lets Playwright start its own Vite on `port` even while `tauri dev` runs on
  // 1420 in the same worktree (Vite 8 `vite:command-lock`).
  webServer: { command: `npm run dev -- --port ${port} --bypass-lock`, url, reuseExistingServer: false },
});
