import { useCallback, useMemo, useState, type Dispatch, type SetStateAction } from "react";
import { commands, type PlanningChangeView_Deserialize } from "../ipc/bindings.ts";
import { problemText } from "../ipc/use-event.ts";
import { issueByKey } from "../store/store.ts";
import type { StoreHandle } from "../store/use-store.ts";
import type { Anchor } from "./FieldMenu.tsx";
import {
  planningChange,
  planningPlan,
  priorityHints,
  withPlanning,
  type PlanningChoice,
  type PlanningField,
  type PlanningMenu,
  type PlanningPlan,
  type PriorityHint,
} from "./planning.ts";
import { plural } from "./sync-info.ts";

// Setting the status, priority, estimate or milestone of one or many issues (docs/prd.md ›
// Keyboard: S, P, M and Shift+E): the menu that is open, what picking writes, and the note
// that says why a change could not be made. State that belongs to this one subject, off Main.

/** The menu of `field` for `keys` (asked again on every render, so it fills in as options arrive), or a note. */
export type Editing =
  | { kind: "menu"; keys: string[]; field: PlanningField; viewRepos: readonly string[] | null; anchor: Anchor }
  | { kind: "note"; text: string; anchor: Anchor };

/** The box a menu opens under: the focused row, the detail's field, or the window's middle. */
export function anchorOf(element: Element | null): Anchor {
  if (element !== null) {
    const box = element.getBoundingClientRect();
    return { left: box.left, top: box.top, bottom: box.bottom };
  }
  const middle = window.innerHeight / 3;
  return { left: window.innerWidth / 2 - 105, top: middle, bottom: middle };
}

/** What a menu or a note on screen is made of. */
export interface PlanningEdit {
  editing: Editing | null;
  /** The plan of the open menu, as the store holds the options now. */
  plan: PlanningPlan | null;
  /** Owners in view with no Priority field, for the priority menu. */
  hints: readonly PriorityHint[];
  /** `S`, `P`, `M`, `Shift+E` or a click: opens the menu, or says why it cannot open. */
  open: (keys: string[], field: PlanningField, anchor: Element | null, viewRepos?: readonly string[]) => void;
  /** What picking an option writes, from the menu, a context menu or the palette. */
  choose: (target: PlanningMenu, choice: PlanningChoice, anchor: Anchor) => void;
  /** A board drop or move: sets this status on these issues. */
  move: (issueIds: string[], name: string, skipped: number, anchor: Element | null) => void;
  /** Says something where the menu would open. */
  say: (text: string, anchor?: Anchor) => void;
  setEditing: Dispatch<SetStateAction<Editing | null>>;
  /** Opens the settings page where one button turns Priority on. */
  openHint: (hint: PriorityHint) => void;
}

export function usePlanningEdit(
  handle: StoreHandle,
  viewer: string | null,
  remember: () => void,
): PlanningEdit {
  const { store, edit: editStore, refresh } = handle;
  const [editing, setEditing] = useState<Editing | null>(null);

  const say = useCallback((text: string, anchor: Anchor = anchorOf(null)) => setEditing({ kind: "note", text, anchor }), []);

  const open = useCallback(
    (keys: string[], field: PlanningField, anchor: Element | null, viewRepos?: readonly string[]) => {
      remember();
      setEditing({ kind: "menu", keys, field, viewRepos: viewRepos ?? null, anchor: anchorOf(anchor) });
    },
    [remember],
  );

  const plan = useMemo(
    () => (editing?.kind === "menu" ? planningPlan(store, editing.keys, editing.field) : null),
    [store, editing],
  );
  const hints = useMemo(() => {
    if (editing?.kind !== "menu" || editing.field !== "Priority") return [];
    const repos =
      editing.viewRepos ?? editing.keys.flatMap((key) => issueByKey(store, key)?.repo ?? []);
    return priorityHints(store, repos, viewer);
  }, [store, editing, viewer]);

  const submit = useCallback(
    (change: PlanningChangeView_Deserialize, issueIds: string[], skipped: number, anchor: Anchor) => {
      if (issueIds.length === 0) return;
      // Shown at once for every issue; the engine queues one change for all of them (ADR-0005).
      const engineHasIt = editStore((s) => withPlanning(s, issueIds, change));
      commands.setIssuePlanning(issueIds, change).then(
        (queued) => {
          engineHasIt();
          // The engine already showed that value: no `changed` follows, so read it again.
          if (!queued) refresh("Issues", issueIds);
          if (skipped > 0) {
            setEditing(
              (now) =>
                now ?? { kind: "note", anchor, text: `Updated ${plural(issueIds.length, "issue", "issues")}; ${skipped} skipped.` },
            );
          }
        },
        (e: unknown) => {
          // The engine refused, with nothing queued: the issues go back to what they were.
          engineHasIt();
          refresh("Issues", issueIds);
          setEditing((now) => now ?? { kind: "note", anchor, text: problemText(e) });
        },
      );
    },
    [editStore, refresh],
  );

  const choose = useCallback(
    (target: PlanningMenu, choice: PlanningChoice, anchor: Anchor) => {
      if (choice.disabled || target.current === choice) return;
      submit(planningChange(target.field, choice), target.issueIds, target.skipped, anchor);
    },
    [submit],
  );

  const move = useCallback(
    (issueIds: string[], name: string, skipped: number, anchor: Element | null) =>
      submit({ kind: "Status", name }, issueIds, skipped, anchorOf(anchor)),
    [submit],
  );

  const openHint = useCallback(
    (hint: PriorityHint) => {
      commands.openOnGithub(hint.url).catch((e: unknown) => say(problemText(e)));
    },
    [say],
  );

  return { editing, plan, hints, open, choose, move, say, setEditing, openHint };
}
