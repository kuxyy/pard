import type { ItemWriteView } from "../ipc/bindings.ts";

// What the planning menus and the detail say about typing and writing (docs/prd.md › Keyboard:
// S, P, M and Shift E). What a menu offers and what a change does is planning.ts's; this is the
// small part both menus share.

/** The choices whose name holds `text`, ignoring case and accents; blank keeps them all. */
export function filterChoices<T extends { name: string }>(choices: readonly T[], text: string): T[] {
  const wanted = fold(text.trim());
  if (wanted === "") return [...choices];
  return choices.filter((c) => fold(c.name).includes(wanted));
}

/** What the row and the detail say about the latest change made in pard. */
export interface WriteNote {
  /** `sending`: waiting for GitHub, or trying again; `refused`: GitHub said no, the value went back. */
  kind: "sending" | "refused";
  /** One line for people. */
  text: string;
}

export function writeNote(write: ItemWriteView | null | undefined): WriteNote | null {
  switch (write?.state) {
    case undefined:
      return null;
    case "Pending":
      return { kind: "sending", text: "Saving to GitHub…" };
    case "Retrying":
      return { kind: "sending", text: `Not saved yet, trying again: ${write.error}` };
    case "Rejected":
      return { kind: "refused", text: `GitHub refused the change: ${write.reason}` };
  }
}

function fold(text: string): string {
  return text.normalize("NFD").replace(/\p{Diacritic}/gu, "").toLowerCase();
}
