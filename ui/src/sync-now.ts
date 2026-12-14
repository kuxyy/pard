// "Sync now" (Issue #33): asks the engine to run its free `304` probes at once. One request at a
// time; the button says "Syncing…" while it runs, for at least `SYNC_NOW_MIN_MS` so the state
// does not flicker. A refresh that finds nothing new spends nothing and sends no `syncStatus`,
// so the state clears on its own instead of waiting for one.

/** The shortest time the button shows "Syncing…". */
export const SYNC_NOW_MIN_MS = 600;

type Listener = () => void;

/** One "Sync now" state, shared by the shortcut, the buttons and the command palette. */
export class SyncNow {
  private syncing = false;
  private readonly listeners = new Set<Listener>();
  private readonly refresh: () => Promise<unknown>;
  private readonly wait: (ms: number) => Promise<void>;

  constructor(refresh: () => Promise<unknown>, wait: (ms: number) => Promise<void>) {
    this.refresh = refresh;
    this.wait = wait;
  }

  isSyncing = (): boolean => this.syncing;

  subscribe = (listener: Listener): (() => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  /** Asks the engine to sync now; a request already running is not repeated. */
  run = async (): Promise<void> => {
    if (this.syncing) return;
    this.set(true);
    try {
      // A failure has nothing to undo: the next interval reads anyway.
      await Promise.all([this.refresh().catch(() => {}), this.wait(SYNC_NOW_MIN_MS)]);
    } finally {
      this.set(false);
    }
  };

  private set(syncing: boolean) {
    this.syncing = syncing;
    for (const listener of this.listeners) listener();
  }
}
