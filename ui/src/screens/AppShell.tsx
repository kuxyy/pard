import "./AppShell.css";
import { useLayoutEffect, useMemo, useState, useSyncExternalStore, type ReactNode } from "react";
import type { SourcesView } from "../ipc/bindings.ts";
import {
  ActionsIcon,
  AppearanceIcon,
  CloseIcon,
  CommandsIcon,
  DocumentsIcon,
  InboxIcon,
  IssuesIcon,
  PardMark,
  PullRequestsIcon,
  ReleasesIcon,
  SignOutIcon,
  SourcesIcon,
  SyncIcon,
} from "../icons/NavIcons.tsx";
import type { Jump } from "../shortcuts/go.ts";
import { HintBar } from "../shortcuts/Keys.tsx";
import { chips, pressed } from "../shortcuts/registry.ts";
import type { StoreHandle } from "../store/use-store.ts";
import { hasNewFailure, PAGE_TITLES, type NavPage } from "./app-shell.ts";
import { initialReadRunning } from "./initial-read.ts";
import type { SyncFeed } from "./Main.tsx";
import { ReadProgressButton, SyncInfoButton } from "./SidebarFooter.tsx";
import { plural, syncInfoLines } from "./sync-info.ts";
import { syncNow } from "./SyncNowButton.tsx";
import { Tooltip, type TooltipLine } from "./Tooltip.tsx";

/** The footer card's notice; a new `key` shows it again after it was closed. */
export interface Notice {
  key: string;
  content: ReactNode;
  onClose?: () => void;
}

interface Props {
  current: NavPage;
  appearanceOpen: boolean;
  /** Unread Inbox items. */
  unread: number;
  /** A dialog or a menu of the page holds the keys: leaving the page waits for it. */
  busy: boolean;
  sources: SourcesView;
  store: StoreHandle;
  feed: SyncFeed;
  notice: Notice | null;
  onJump: (to: Jump) => void;
  onCommands: () => void;
  onAppearance: () => void;
  onSignOut: () => void;
  /** The current page's actions, at the right of the title row. */
  titleActions?: ReactNode;
  children: ReactNode;
}

/**
 * The frame of every signed-in page: a sidebar with the navigation, the utilities and the sync
 * status, and beside it the page's title row, its card (scrolling on its own) and the hint bar.
 */
export function AppShell({
  current, appearanceOpen, unread, busy, sources, store, feed, notice,
  onJump, onCommands, onAppearance, onSignOut, titleActions, children,
}: Props) {
  // Ctrl+, (Cmd+, on macOS) opens the sources, as Settings does in most desktop apps; single
  // letters are kept for the PRD's keys.
  useLayoutEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (pressed(e, "app.sources")) {
        e.preventDefault();
        onJump("sources");
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onJump]);

  const syncing = useSyncExternalStore(syncNow.subscribe, syncNow.isSyncing);
  const page = (
    id: NavPage,
    to: Jump,
    label: string,
    icon: ReactNode,
    lines: readonly TooltipLine[],
    extra?: ReactNode,
    disabled = busy,
  ) => (
    <Tooltip lines={lines} side="right">
      {(trigger) => (
        <button
          type="button"
          className="sidebar-item hoverable"
          aria-current={current === id ? "page" : undefined}
          disabled={disabled}
          {...trigger}
          onClick={() => onJump(to)}
        >
          {icon}
          <span className="sidebar-label">{label}</span>
          {extra}
        </button>
      )}
    </Tooltip>
  );

  return (
    <div className="app-shell">
      <aside className="sidebar">
        <div className="brand">
          <PardMark />
          <span>pard</span>
        </div>
        <nav aria-label="Pages" className="sidebar-nav">
          {page("inbox", "inbox", "Inbox", <InboxIcon />, [{ label: "Inbox", keys: chips("go.inbox") }],
            unread > 0 && <span className="sidebar-count">{unread}</span>)}
          {page("issues", "issues", "Issues", <IssuesIcon />, [
            { label: "Issues", keys: chips("go.issues") },
            { label: "List", keys: chips("go.list") },
            { label: "Board", keys: chips("go.board") },
          ])}
          {page("prs", "prs", "Pull requests", <PullRequestsIcon />, [{ label: "Pull requests", keys: chips("go.prs") }])}
          {page("releases", "releases", "Releases", <ReleasesIcon />, [{ label: "Releases", keys: chips("go.releases") }])}
          {page("actions", "actions", "Actions", <ActionsIcon />, [{ label: "Actions", keys: chips("go.actions") }])}
          <Tooltip label="Documents arrive in milestone 11" side="right">
            {(trigger) => (
              <button type="button" className="sidebar-item soon hoverable" aria-disabled="true" {...trigger}>
                <DocumentsIcon />
                <span className="sidebar-label">Documents</span>
                <span className="sidebar-soon">Soon</span>
              </button>
            )}
          </Tooltip>
        </nav>

        <div className="sidebar-bottom">
          <NoticeCard notice={notice} failures={feed.last?.failures ?? NO_FAILURES} problem={store.problem} />
          <nav aria-label="App" className="sidebar-nav">
            <Tooltip label="Sync now" keys={chips("app.sync")} side="right">
              {(trigger) => (
                <button
                  type="button"
                  className="sidebar-item hoverable"
                  disabled={busy}
                  aria-busy={syncing}
                  {...trigger}
                  onClick={() => void syncNow.run()}
                >
                  <SyncIcon />
                  <span className="sidebar-label">{syncing ? "Syncing…" : "Sync now"}</span>
                </button>
              )}
            </Tooltip>
            <Tooltip label="Commands" keys={chips("app.commands")} side="right">
              {(trigger) => (
                <button
                  type="button"
                  className="sidebar-item hoverable"
                  disabled={busy}
                  {...trigger}
                  onClick={onCommands}
                >
                  <CommandsIcon />
                  <span className="sidebar-label">Commands</span>
                </button>
              )}
            </Tooltip>
            {page("sources", "sources", "Sources", <SourcesIcon />, [{ label: "Sources", keys: chips("app.sources") }], undefined, false)}
            <button
              type="button"
              className="sidebar-item hoverable"
              aria-current={appearanceOpen ? "true" : undefined}
              disabled={busy}
              onClick={onAppearance}
            >
              <AppearanceIcon />
              <span className="sidebar-label">Appearance</span>
            </button>
            <button type="button" className="sidebar-item hoverable" onClick={onSignOut}>
              <SignOutIcon />
              <span className="sidebar-label">Sign out</span>
            </button>
          </nav>
          <div className="sidebar-footer">
            <SyncInfoButton
              lines={syncInfoLines({
                repos: sources.repos.length,
                projects: sources.projects.length,
                loaded: store.loaded,
                issues: store.store.issues.size,
                last: feed.last,
                changedIds: feed.changedIds,
                reading: initialReadRunning(feed.initial),
              })}
              problem={store.problem}
              failures={feed.last?.failures ?? NO_FAILURES}
            />
            <ReadProgressButton reads={feed.initial} />
          </div>
        </div>
      </aside>
      <div className="app-page">
        <header className="app-title">
          <h1>{PAGE_TITLES[current]}</h1>
          <div className="app-title-actions">{titleActions}</div>
        </header>
        <div className="app-main">
          <main className="app-content">{children}</main>
        </div>
        <div className="app-footer">
          <HintBar />
        </div>
      </div>
    </div>
  );
}

const NO_FAILURES: readonly string[] = [];

/** The card above the utilities: the notice and the failed reads. Nothing to say, no card. */
function NoticeCard({ notice, failures, problem }: {
  notice: Notice | null;
  failures: readonly string[];
  /** Why the local copy could not be read. */
  problem: string | null;
}) {
  const [closedNotice, setClosedNotice] = useState<string | null>(null);
  const [dismissed, setDismissed] = useState<ReadonlySet<string>>(new Set());
  const troubles = useMemo(() => (problem === null ? failures : [problem, ...failures]), [problem, failures]);
  const shownNotice = notice !== null && notice.key !== closedNotice ? notice : null;
  const shownTroubles = hasNewFailure(troubles, dismissed);
  if (shownNotice === null && !shownTroubles) return null;
  return (
    <>
      {shownNotice !== null && (
        <div className="notice-card">
          {shownNotice.content}
          <CloseButton
            label="Close notice"
            onClose={() => {
              setClosedNotice(shownNotice.key);
              shownNotice.onClose?.();
            }}
          />
        </div>
      )}
      {shownTroubles && (
        <div className="notice-card" role="alert">
          {problem !== null && <p className="problem">{problem}</p>}
          {failures.length > 0 && (
            <>
              <p className="problem">{plural(failures.length, "read failed", "reads failed")}</p>
              <p className="secondary">{failures[0]}</p>
            </>
          )}
          <CloseButton label="Close failed reads" onClose={() => setDismissed(new Set(troubles))} />
        </div>
      )}
    </>
  );
}

function CloseButton({ label, onClose }: { label: string; onClose: () => void }) {
  return (
    <button type="button" className="notice-close hoverable" aria-label={label} onClick={onClose}>
      <CloseIcon />
    </button>
  );
}
