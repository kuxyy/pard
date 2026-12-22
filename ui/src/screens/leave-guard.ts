// Every way out of a page asks here first, so text being edited is never dropped without a question.

export interface LeaveGuard {
  /** Whether leaving now would drop text. */
  dirty: () => boolean;
  /** Shows the question; `go` runs after Discard, or after a Save that went through. */
  ask: (go: () => void) => void;
  /** Closes the editor; nothing would be lost. */
  close: () => void;
}

export function createLeaveGuards(): { register(guard: LeaveGuard): () => void; leave(go: () => void): void } {
  const guards: { guard: LeaveGuard }[] = [];
  return {
    register(guard) {
      const entry = { guard };
      guards.push(entry);
      return () => {
        const at = guards.indexOf(entry);
        if (at >= 0) guards.splice(at, 1);
      };
    },
    leave(go) {
      const guard = guards.at(-1)?.guard;
      if (guard?.dirty()) {
        guard.ask(go);
        return;
      }
      guard?.close();
      go();
    },
  };
}

export const leaveGuards = createLeaveGuards();
