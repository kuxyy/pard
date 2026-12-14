import { commands } from "../ipc/bindings.ts";
import { SyncNow } from "../sync-now.ts";

/** The app's one "Sync now", shared by `Ctrl+R`, the sidebar and the command palette. */
export const syncNow = new SyncNow(
  () => commands.refreshNow(),
  (ms) => new Promise((resolve) => setTimeout(resolve, ms)),
);
