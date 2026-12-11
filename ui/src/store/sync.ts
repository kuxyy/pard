import type { Entity } from "../ipc/bindings.ts";
import { problemText } from "../ipc/use-event.ts";
import { applyFetched, EMPTY_STORE, loadStore, type Snapshot, type Store } from "./store.ts";

/** Where the store's data comes from: the generated `commands.snapshot` and `commands.fetch`. */
export interface StoreSource {
  snapshot: () => Promise<Snapshot>;
  fetch: (entity: Entity, ids: string[]) => Promise<Snapshot>;
}

/** What screens see: the store, whether the snapshot arrived, and the last problem. */
export interface StoreState {
  store: Store;
  loaded: boolean;
  /** The last failed `snapshot` or `fetch`, for people; `null` once one succeeds. */
  problem: string | null;
}

export const INITIAL_STATE: StoreState = { store: EMPTY_STORE, loaded: false, problem: null };

export interface StoreSync {
  /** Reads the whole snapshot again: on start and when the sources change. */
  load: () => Promise<void>;
  /** A `changed { entity, ids }` event: fetches those ids and patches the store. */
  changed: (entity: Entity, ids: string[]) => Promise<void>;
  /**
   * A change the user just made, shown at once without waiting for the queue (ADR-0005 point
   * 1). Until the engine holds it, a `load` or `fetch` answer cannot take it back: it is applied
   * again on every answer to a load or fetch asked before the returned function is called. Call
   * it once the engine's command answered; from then on the engine's copy replaces the edit.
   */
  edit: (change: (store: Store) => Store) => () => void;
  /** Stops publishing; what is still running is dropped. */
  stop: () => void;
}

/**
 * Keeps a store in step with the engine. Loads and fetches run one at a time, in the order they
 * were asked, so an older answer never overwrites a newer one; a change heard before the
 * snapshot arrived is fetched after it.
 */
export function storeSync(source: StoreSource, publish: (state: StoreState) => void): StoreSync {
  let state = INITIAL_STATE;
  let stopped = false;
  let queue: Promise<void> = Promise.resolve();
  type Change = (store: Store) => Store;
  // Edits the engine may not hold yet, oldest first.
  let unsettled: { change: Change }[] = [];
  // For the load or fetch running now: the edits to apply again on its answer.
  let replay: { change: Change }[] = [];
  const withEdits = (store: Store) => replay.reduce((s, e) => e.change(s), store);

  const set = (next: StoreState) => {
    state = next;
    if (!stopped) publish(state);
  };
  const enqueue = (work: () => Promise<void>): Promise<void> => {
    queue = queue.then(async () => {
      if (stopped) return;
      replay = [...unsettled];
      try {
        await work();
      } catch (e) {
        set({ ...state, problem: problemText(e) });
      } finally {
        replay = [];
      }
    });
    return queue;
  };

  return {
    load: () =>
      enqueue(async () => {
        const snapshot = await source.snapshot();
        set({ store: withEdits(loadStore(snapshot)), loaded: true, problem: null });
      }),
    changed: (entity, ids) =>
      enqueue(async () => {
        if (ids.length === 0) return;
        const fetched = await source.fetch(entity, ids);
        set({ ...state, store: withEdits(applyFetched(state.store, entity, ids, fetched)), problem: null });
      }),
    edit: (change) => {
      if (!state.loaded) return () => {};
      const edit = { change };
      unsettled.push(edit);
      replay.push(edit);
      set({ ...state, store: change(state.store) });
      return () => {
        unsettled = unsettled.filter((e) => e !== edit);
      };
    },
    stop: () => {
      stopped = true;
    },
  };
}
