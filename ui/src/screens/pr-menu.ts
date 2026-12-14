// What the context menu of a pull request row offers (docs/design.md › Context menu). Pure: it
// says which entries there are and what each one asks for; the list carries it out.

import type { PullRequest } from "../store/store.ts";
import type { MenuEntry } from "./context-menu.ts";

export interface PrMenuActions {
  /** Opens the pull request on its reviewer popover, the same flow as "Add reviewer". */
  requestReviewer: () => void;
  openOnGithub: (url: string) => void;
  copy: (text: string) => void;
}

export function prMenu(pr: PullRequest, actions: PrMenuActions): MenuEntry[] {
  return [
    // As in the detail, only an open pull request takes a reviewer.
    { label: "Request reviewer", run: actions.requestReviewer, disabled: pr.state !== "open" },
    { separator: true },
    { label: "Open on GitHub", run: () => actions.openOnGithub(pr.url) },
    { label: "Copy link", run: () => actions.copy(pr.url) },
    { label: "Copy branch name", run: () => actions.copy(pr.head_ref_name) },
  ];
}
