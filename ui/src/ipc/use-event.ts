import { useEffect, useRef } from "react";
import type { EventCallback, UnlistenFn } from "@tauri-apps/api/event";

/** A generated event from `events` in bindings.ts: only its `listen` is used. */
interface Listenable<T> {
  listen: (cb: EventCallback<T>) => Promise<UnlistenFn>;
}

/**
 * Listens to an engine event while the component is mounted. The handler may change between
 * renders without listening again.
 */
export function useEvent<T>(event: Listenable<T>, handler: (payload: T) => void): void {
  const latest = useRef(handler);
  useEffect(() => {
    latest.current = handler;
  });
  useEffect(() => {
    let stopped = false;
    let unlisten: UnlistenFn | undefined;
    event
      .listen((e) => {
        if (!stopped) latest.current(e.payload);
      })
      .then((fn) => {
        if (stopped) fn();
        else unlisten = fn;
      });
    return () => {
      stopped = true;
      unlisten?.();
    };
  }, [event]);
}

/** A failed command rejects with the engine's message, a string; anything else is shown as is. */
export function problemText(error: unknown): string {
  if (typeof error === "string") return error;
  if (error instanceof Error) return error.message;
  return String(error);
}
