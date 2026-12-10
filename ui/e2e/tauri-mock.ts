import type { Page } from "@playwright/test";

/**
 * Replaces the Tauri IPC in the page: `commands.*` in src/ipc/bindings.ts end in
 * `window.__TAURI_INTERNALS__.invoke`. Each test says what every command answers.
 */
export async function mockIpc(page: Page, answers: Record<string, unknown>): Promise<void> {
  await page.addInitScript((answers) => {
    let next = 0;
    Object.assign(window, {
      __TAURI_INTERNALS__: {
        invoke: async (cmd: string) => {
          if (cmd in answers) return answers[cmd];
          throw new Error(`no mock for the command ${cmd}`);
        },
        transformCallback: () => next++,
        unregisterCallback: () => {},
      },
    });
  }, answers);
}
