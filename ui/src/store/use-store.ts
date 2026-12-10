import { useEffect, useRef, useState } from "react";
import { commands, events } from "../ipc/bindings.ts";
import { useEvent } from "../ipc/use-event.ts";
import { INITIAL_STATE, storeSync, type StoreState, type StoreSync } from "./sync.ts";

/**
 * The in-memory store (ADR-0006) for the app's lifetime. While `sourcesKey` is not `null` it is
 * loaded from the engine's snapshot, loaded again when the key changes (new sources), and patched
 * by every `changed` event. `null` (signed out, no sources yet) empties it.
 */
export function useStore(sourcesKey: string | null): StoreState {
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

  return state;
}
