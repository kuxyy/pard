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
import type { ProjectSync } from "../store/store.ts";
import type { StoreHandle } from "../store/use-store.ts";
import { activeEntry, hasNewFailure, PAGE_TITLES, type NavEntry, type NavPage } from "./app-shell.ts";
import { scopeKey, scopeTitle, type Scope } from "./scope.ts";
import type { PardProject } from "./project-sources.ts";
import { SidebarProjects } from "./SidebarProjects.tsx";
import { initialReadRunning } from "./initial-read.ts";
import type { SyncFeed } from "./Main.tsx";
import { ReadProgressButton, SyncInfoButton } from "./SidebarFooter.tsx";
import { plural, syncInfoLines } from "./sync-info.ts";
import { syncNow } from "./SyncNowButton.tsx";
import { Tooltip, type TooltipLine } from "./Tooltip.tsx";

interface Props {
  current: NavPage;
  /** The open scope: its sidebar entry is current on the issues, and names the title row. */
  scope: Scope;
  onOpenScope: (scope: Scope) => void;
  appearanceOpen: boolean;
  /** A dialog holds the keys: the shell's own shortcut waits too. */
  keysOff: boolean;
  /** Unread Inbox items. */
  unread: number;
  /** A dialog or a menu of the page holds the keys: leaving the page waits for it. */
  busy: boolean;
  /** A project dialog is open: it holds the whole sidebar, Sources and Sign out too. */
  locked: boolean;
  sources: SourcesView;
  /** The pard projects, in the user's order, and the open issues none of them holds. */
  projects: readonly PardProject[];
  unfiled: number;
  /** Why the last reorder was refused. */
  reorderNote: string | null;
  onNewProject: () => void;
  /** How the projects are kept, and the dialog that turns it on. */
  projectSync: ProjectSync;
  onSyncProjects: () => void;
  onEditProject: (id: string) => void;
  onMoveProject: (id: string, by: "up" | "down") => void;
  onReorderProjects: (ids: string[]) => void;
  onDeleteProject: (id: string) => void;
  store: StoreHandle;
  feed: SyncFeed;
  onJump: (to: Jump) => void;
  onCommands: () => void;
  onAppearance: () => void;
  onSignOut: () => void;
  children: ReactNode;
}

/**
 * The frame of every signed-in page: a sidebar with the navigation, the utilities and the sync
 * status, and beside it the page's title row, its card (scrolling on its own) and the hint bar.
 */
export function AppShell({
  current, scope, onOpenScope, appearanceOpen, keysOff, unread, busy, locked, sources, projects, unfiled, reorderNote,
  onNewProject, projectSync, onSyncProjects, onEditProject, onMoveProject, onReorderProjects, onDeleteProject, store, feed,
  onJump, onCommands, onAppearance, onSignOut, children,
}: Props) {
  // Ctrl+, (Cmd+, on macOS) opens the sources, as Settings does in most desktop apps; single
  // letters are kept for the PRD's keys.
  useLayoutEffect(() => {
    if (keysOff) return;
    const onKey = (e: KeyboardEvent) => {
      if (pressed(e, "app.sources")) {
        e.preventDefault();
        onJump("sources");
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onJump, keysOff]);

  const syncing = useSyncExternalStore(syncNow.subscribe, syncNow.isSyncing);
  const entry = activeEntry(current, scope);
  const page = (
    id: NavEntry,
    go: Jump | (() => void),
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
          data-entry={id}
          aria-current={entry === id ? "page" : undefined}
          disabled={disabled}
          {...trigger}
          onClick={typeof go === "function" ? go : () => onJump(go)}
        >
          {icon}
          <span className="sidebar-label">{label}</span>
          {extra}
        </button>
      )}
    </Tooltip>
  );
  // G I, G L, G B, G T and G D go to the open scope, so only its entry names them.
  const scopeLines = (of: Scope, label: string): TooltipLine[] =>
    scopeKey(of) === scopeKey(scope)
      ? [
          { label, keys: chips("go.issues") },
          { label: "List", keys: chips("go.list") },
          { label: "Board", keys: chips("go.board") },
          { label: "Timeline", keys: chips("go.timeline") },
          { label: "Split", keys: chips("go.split") },
        ]
      : [{ label }];
  const title = current === "issues" ? scopeTitle(scope, projects) : PAGE_TITLES[current];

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
          {page("all", () => onOpenScope({ kind: "all" }), PAGE_TITLES.issues, <IssuesIcon />, scopeLines({ kind: "all" }, PAGE_TITLES.issues))}
        </nav>
        <SidebarProjects
          projects={projects}
          unfiled={unfiled}
          scope={scope}
          onIssues={entry === scopeKey(scope)}
          busy={busy}
          lines={scopeLines}
          note={reorderNote}
          onOpenScope={onOpenScope}
          onNew={onNewProject}
          sync={projectSync}
          onSync={onSyncProjects}
          onEdit={onEditProject}
          onMove={onMoveProject}
          onReorder={onReorderProjects}
          onDelete={onDeleteProject}
        />

        <div className="sidebar-bottom">
          <NoticeCard failures={feed.last?.failures ?? NO_FAILURES} problem={store.problem} />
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
            {page("sources", "sources", "Sources", <SourcesIcon />, [{ label: "Sources", keys: chips("app.sources") }], undefined, locked)}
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
            <button type="button" className="sidebar-item hoverable" disabled={locked} onClick={onSignOut}>
              <SignOutIcon />
              <span className="sidebar-label">Sign out</span>
            </button>
          </nav>
          <div className="sidebar-footer">
            <SyncInfoButton
              lines={syncInfoLines({
                repos: sources.repos.length,
                projects: projects.length,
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
          <h1>{title}</h1>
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

/** The card above the utilities: the failed reads. Nothing to say, no card. */
function NoticeCard({ failures, problem }: {
  failures: readonly string[];
  /** Why the local copy could not be read. */
  problem: string | null;
}) {
  const [dismissed, setDismissed] = useState<ReadonlySet<string>>(new Set());
  const troubles = useMemo(() => (problem === null ? failures : [problem, ...failures]), [problem, failures]);
  const shownTroubles = hasNewFailure(troubles, dismissed);
  if (!shownTroubles) return null;
  return (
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
  );
}

function CloseButton({ label, onClose }: { label: string; onClose: () => void }) {
  return (
    <button type="button" className="notice-close hoverable" aria-label={label} onClick={onClose}>
      <CloseIcon />
    </button>
  );
}
