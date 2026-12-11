import { useCallback, useEffect, useRef, useState } from "react";
import { commands, events, type Entity } from "../ipc/bindings.ts";
import { useEvent } from "../ipc/use-event.ts";
import type { Store } from "./store.ts";
import { INITIAL_STATE, storeSync, type StoreState, type StoreSync } from "./sync.ts";

/** The store, and the two ways a screen changes it: a change made now, and a fetch again. */
export interface StoreHandle extends StoreState {
  /**
   * Shows a change the user just made at once (see `StoreSync.edit`). Call what it returns once
   * the engine's command answered.
   */
  edit: (change: (store: Store) => Store) => () => void;
  /** Fetches these ids again, as a `changed` event would: to undo an `edit` the engine refused. */
  refresh: (entity: Entity, ids: string[]) => void;
}

/**
 * The in-memory store (ADR-0006) for the app's lifetime. While `sourcesKey` is not `null` it is
 * loaded from the engine's snapshot, loaded again when the key changes (new sources), and patched
 * by every `changed` event. `null` (signed out, no sources yet) empties it.
 */
export function useStore(sourcesKey: string | null): StoreHandle {
  const [state, setState] = useState<StoreState>(INITIAL_STATE);
  const sync = useRef<StoreSync | null>(null);

  useEffect(() => {
    if (sourcesKey === null) return;
    const current = storeSync({ snapshot: commands.snapshot, fetch: commands.fetch }, setState);
    sync.current = current;
    void current.load();
    return () => {
      current.stop();
      if (sync.current === current) sync.current = null;
      setState(INITIAL_STATE);
    };
  }, [sourcesKey]);

  useEvent(events.changed, (c) => void sync.current?.changed(c.entity, c.ids));

  const edit = useCallback((change: (store: Store) => Store) => sync.current?.edit(change) ?? (() => {}), []);
  const refresh = useCallback((entity: Entity, ids: string[]) => void sync.current?.changed(entity, ids), []);
  return { ...state, edit, refresh };
}
