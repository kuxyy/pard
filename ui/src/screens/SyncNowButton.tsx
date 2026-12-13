import { useSyncExternalStore } from "react";
import { commands } from "../ipc/bindings.ts";
import { SyncNow } from "../sync-now.ts";

/** The app's one "Sync now", shared by `Ctrl+R`, the top bars and the command palette. */
export const syncNow = new SyncNow(
  () => commands.refreshNow(),
  (ms) => new Promise((resolve) => setTimeout(resolve, ms)),
);

/** The top bar's "Sync now" (`Ctrl+R`): runs the engine's free probes at once (Issue #33). */
export function SyncNowButton({ disabled = false }: { disabled?: boolean }) {
  const syncing = useSyncExternalStore(syncNow.subscribe, syncNow.isSyncing);
  return (
    <button type="button" className="button secondary" disabled={disabled} aria-busy={syncing}
      onClick={() => void syncNow.run()}>
      {syncing ? "Syncing…" : "Sync now"} <kbd className="key">Ctrl</kbd><kbd className="key">R</kbd>
    </button>
  );
}
