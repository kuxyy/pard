// What the sidebar says about a newer pard. Pure: the button draws it.

import type { UpdateView } from "../ipc/bindings.ts";

/** How often pard asks GitHub Releases again while it stays open. */
export const UPDATE_CHECK_MS = 6 * 60 * 60 * 1000;

export type UpdateState =
  | { kind: "none" }
  | { kind: "found"; update: UpdateView }
  | { kind: "installing"; update: UpdateView }
  | { kind: "failed"; update: UpdateView; problem: string };

/** The button's words and its tooltip. */
export function updateText(state: UpdateState): { label: string; tooltip: string } | null {
  if (state.kind === "none") return null;
  const { version, how } = state.update;
  const out = `pard ${version} is out.`;
  if (state.kind === "installing") return { label: "Updating", tooltip: `Installing pard ${version}; pard restarts when it is done.` };
  const next = how.kind === "Restart" ? "Install it and restart." : "Download it from GitHub.";
  if (state.kind === "failed") return { label: "Update", tooltip: `${out} The update failed: ${state.problem} Try again.` };
  return { label: "Update", tooltip: `${out} ${next}` };
}
