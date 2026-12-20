// Loads the Keyline catalogue (`catalogue.ts`) once, on its own chunk, and tells the screens when
// it is there. `App` starts the load at sign-in; an icon drawn before it lands is an empty box of
// the same size, never another drawing.

import { useSyncExternalStore } from "react";
import type { Catalogue } from "./catalogue.ts";

let catalogue: Catalogue | null = null;
let loading: Promise<Catalogue> | null = null;
const listeners = new Set<() => void>();

/** Starts the load, once; later calls get the same promise. */
export function loadCatalogue(): Promise<Catalogue> {
  // No import attribute: Vite turns the JSON into a module itself, and a browser given
  // `with { type: "json" }` refuses the JavaScript it serves.
  loading ??= import("./keyline-catalogue.json").then((module) => {
    catalogue = module.default as Catalogue;
    for (const listener of listeners) listener();
    return catalogue;
  });
  return loading;
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  void loadCatalogue();
  return () => listeners.delete(listener);
}

/** The catalogue once it has loaded, `null` before; the component draws again when it lands. */
export function useCatalogue(): Catalogue | null {
  return useSyncExternalStore(subscribe, () => catalogue, () => catalogue);
}
