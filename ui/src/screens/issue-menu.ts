// What the context menu of an issue row offers (docs/design.md › Context menu). Pure: it says
// which entries there are and what each one asks for; the list carries it out.

import type { ReactNode } from "react";
import { issueByKey, type Store } from "../store/store.ts";
import type { MenuEntry, MenuItem } from "./context-menu.ts";
import { bulkEditPlan, type BulkEditTarget, type FieldChoice, type FieldRole } from "./field-edit.ts";

/** How many issue pages one choice opens: each is a browser tab. */
export const OPEN_LIMIT = 10;

export interface IssueMenuActions {
  /** The option marker of the `S` and `P` menus. */
  marker: (choice: FieldChoice) => ReactNode;
  /** The same write as picking from the `S` or `P` menu. */
  setField: (target: BulkEditTarget, choice: FieldChoice) => void;
  /** `S` or `P` cannot change these issues: says why, as the key does. */
  explain: (role: FieldRole) => void;
  openOnGithub: (urls: string[]) => void;
  copy: (text: string) => void;
}

export function issueUrl(repo: string, number: number): string {
  return `https://github.com/${repo}/issues/${number}`;
}

/** The menu for the issues `keys` names: the focused one, or the selection. */
export function issueMenu(
  store: Store,
  keys: readonly string[],
  projectOrder: readonly string[],
  actions: IssueMenuActions,
): MenuEntry[] {
  const field = (role: FieldRole, shortcut: "list.status" | "list.priority"): MenuItem => {
    const plan = bulkEditPlan(store, keys, role, projectOrder);
    if (plan.kind === "note") return { label: role, shortcut, run: () => actions.explain(role) };
    const { target } = plan;
    return {
      label: role,
      shortcut,
      children: target.choices.map((choice) => ({
        label: choice.name,
        icon: actions.marker(choice),
        checked: choice === target.current,
        run: () => actions.setField(target, choice),
      })),
    };
  };

  // An issue created in pard has no number, so no page, until GitHub confirms it.
  const confirmed = keys.flatMap((key) => {
    const issue = issueByKey(store, key);
    return issue === undefined || issue.number === 0 ? [] : [issue];
  });
  const several = confirmed.length > 1;
  const link = (label: string, run: () => void): MenuItem => ({ label, run, disabled: confirmed.length === 0 });
  const urls = () => confirmed.map((issue) => issueUrl(issue.repo, issue.number));

  // `#12` as GitHub links it inside the repository; across repositories it needs their names.
  const oneRepo = new Set(confirmed.map((issue) => issue.repo)).size === 1;
  const numbers = () => confirmed.map((issue) => `${oneRepo ? "" : issue.repo}#${issue.number}`);

  return [
    field("Status", "list.status"),
    field("Priority", "list.priority"),
    { separator: true },
    {
      ...link(several ? `Open ${confirmed.length} on GitHub` : "Open on GitHub", () => actions.openOnGithub(urls())),
      ...(confirmed.length > OPEN_LIMIT && { disabled: true, reason: `Up to ${OPEN_LIMIT} at a time` }),
    },
    link(several ? "Copy links" : "Copy link", () => actions.copy(urls().join("\n"))),
    link(several ? "Copy numbers" : "Copy number", () => actions.copy(numbers().join("\n"))),
  ];
}
