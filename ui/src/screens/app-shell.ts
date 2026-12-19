// What the app shell shows, worked out from the app's state (AppShell.tsx draws it).
import { viewEntryKey } from "./saved-views.ts";
import { ALL_ISSUES_TITLE, scopeKey, type Scope } from "./scope.ts";

/** The sidebar entries that are pages: the current one is highlighted. */
export type NavPage = "inbox" | "issues" | "views" | "prs" | "releases" | "actions" | "sources";

/** What the title row calls each page. */
export const PAGE_TITLES: Record<NavPage, string> = {
  inbox: "Inbox",
  issues: ALL_ISSUES_TITLE,
  views: "Views",
  prs: "Pull requests",
  releases: "Releases",
  actions: "Actions",
  sources: "Sources",
};

/**
 * The sidebar entry of what is on screen. Inbox, pull requests, views and releases all live on the
 * main screen, where the earlier one wins. The list, the board and the issue detail are all Issues.
 */
export function activePage(state: {
  screen: "main" | "sources" | "actions";
  inbox: boolean;
  prs: boolean;
  releasesOpen: boolean;
  viewsOpen?: boolean;
}): NavPage {
  if (state.screen !== "main") return state.screen;
  if (state.inbox) return "inbox";
  if (state.prs) return "prs";
  if (state.viewsOpen) return "views";
  return state.releasesOpen ? "releases" : "issues";
}

/** A sidebar entry: a page, the scope of the issues (`all` or `project:<id>`), or a pinned view. */
export type NavEntry = Exclude<NavPage, "issues"> | ReturnType<typeof scopeKey> | ReturnType<typeof viewEntryKey>;

/** The entry to mark as current: on the issues, the open view's or scope's. */
export function activeEntry(page: NavPage, scope: Scope, activeViewId: string | null = null): NavEntry {
  if (page !== "issues") return page;
  return activeViewId !== null ? viewEntryKey(activeViewId) : scopeKey(scope);
}

/**
 * Whether the card about failed reads shows: only when a failure the user has not dismissed is
 * there. Dismissed failures that keep failing stay quiet.
 */
export function hasNewFailure(failures: readonly string[], dismissed: ReadonlySet<string>): boolean {
  return failures.some((failure) => !dismissed.has(failure));
}
