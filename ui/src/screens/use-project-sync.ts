// The project sync dialog's state and its two commands (ADR-0013). The engine says how the sync
// stands through the store; this only opens the dialog and turns the sync on and off.

import { useState } from "react";
import { commands, type SyncTargetView } from "../ipc/bindings.ts";
import type { ProjectSync } from "../store/store.ts";

/** The id `changed` names for the sync: there is only one. */
export const PROJECT_SYNC_ID = "project_sync";

export interface UseProjectSync {
  sync: ProjectSync;
  /** Asks the store to read the sync again, once a command changed it. */
  refresh: (entity: "ProjectSync", ids: string[]) => void;
}

export function useProjectSync({ sync, refresh }: UseProjectSync) {
  const [open, setOpen] = useState(false);
  const show = () => setOpen(true);
  const hide = () => setOpen(false);

  return {
    sync,
    open,
    /** Reads the state again: the engine announces a change of it, not each check that found none. */
    look: () => refresh("ProjectSync", [PROJECT_SYNC_ID]),
    show,
    hide,
    /** Rejects with the engine's refusal (`code`, `message`). */
    enable: async (target: SyncTargetView) => {
      await commands.enableProjectSync(target);
      refresh("ProjectSync", [PROJECT_SYNC_ID]);
    },
    /** Rejects with the engine's refusal (`code`, `message`). */
    disable: async () => {
      await commands.disableProjectSync();
      refresh("ProjectSync", [PROJECT_SYNC_ID]);
    },
  };
}
