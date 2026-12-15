// What the app shell shows, worked out from the app's state (AppShell.tsx draws it).

/** The sidebar entries that are pages: the current one is highlighted. */
export type NavPage = "inbox" | "issues" | "prs" | "releases" | "actions" | "sources";

/** What the title row calls each page. */
export const PAGE_TITLES: Record<NavPage, string> = {
  inbox: "Inbox",
  issues: "Issues",
  prs: "Pull requests",
  releases: "Releases",
  actions: "Actions",
  sources: "Sources",
};

/**
 * The sidebar entry of what is on screen. Inbox, pull requests and releases all live on the main
 * screen, where the earlier one wins. The list, the board and the issue detail are all Issues.
 */
export function activePage(state: {
  screen: "main" | "sources" | "actions";
  inbox: boolean;
  prs: boolean;
  releasesOpen: boolean;
}): NavPage {
  if (state.screen !== "main") return state.screen;
  if (state.inbox) return "inbox";
  if (state.prs) return "prs";
  return state.releasesOpen ? "releases" : "issues";
}

/**
 * Whether the card about failed reads shows: only when a failure the user has not dismissed is
 * there. Dismissed failures that keep failing stay quiet.
 */
export function hasNewFailure(failures: readonly string[], dismissed: ReadonlySet<string>): boolean {
  return failures.some((failure) => !dismissed.has(failure));
}
