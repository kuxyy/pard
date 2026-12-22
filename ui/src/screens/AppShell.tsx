import "./AppShell.css";
import {
  useCallback,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
  type KeyboardEvent as ReactKeyboardEvent,
  type MouseEvent as ReactMouseEvent,
  type ReactNode,
} from "react";
import type { SourcesView } from "../ipc/bindings.ts";
import { CheckMarkIcon, PlusIcon } from "../icons/GitHubIcons.tsx";
import { SavedViewIcon } from "../icons/ProjectIcons.tsx";
import {
  ActionsIcon,
  AppearanceIcon,
  CloseIcon,
  CommandsIcon,
  CustomizeIcon,
  DocumentsIcon,
  InboxIcon,
  IssuesIcon,
  MoreIcon,
  PardMark,
  PinIcon,
  PullRequestsIcon,
  ReleasesIcon,
  SidebarChevron,
  SignOutIcon,
  SourcesIcon,
  SyncIcon,
  ViewsIcon,
} from "../icons/NavIcons.tsx";
import type { Jump } from "../shortcuts/go.ts";
import { KeyChips } from "../shortcuts/KeyChips.tsx";
import { HintBar } from "../shortcuts/Keys.tsx";
import { chips, pressed } from "../shortcuts/registry.ts";
import type { ProjectSync } from "../store/store.ts";
import type { StoreHandle } from "../store/use-store.ts";
import { activeEntry, hasNewFailure, PAGE_TITLES, type NavEntry, type NavPage } from "./app-shell.ts";
import { ContextMenu, type ContextMenuRequest } from "./ContextMenu.tsx";
import { menuAt } from "./context-menu.ts";
import { scopeKey, scopeTitle, type Scope } from "./scope.ts";
import type { PardProject } from "./project-sources.ts";
import {
  pinnedGlobalViews,
  summarizeView,
  viewEntryKey,
  type SavedView,
} from "./saved-views.ts";
import {
  isModuleHidden,
  moreWorkspaceModules,
  OPTIONAL_MODULE_LABELS,
  OPTIONAL_MODULE_ORDER,
  visibleWorkspaceModules,
  type OptionalModuleId,
  type SidebarPreferences,
} from "./sidebar-prefs.ts";
import { usePanelPlacement } from "./use-popover.ts";
import { pinnedViewMenu } from "./sidebar-projects.ts";
import { SidebarProjects } from "./SidebarProjects.tsx";
import { initialReadRunning } from "./initial-read.ts";
import type { SyncFeed } from "./Main.tsx";
import { ReadProgressButton, SyncInfoButton } from "./SidebarFooter.tsx";
import { plural, syncInfoLines } from "./sync-info.ts";
import { syncNow } from "./SyncNowButton.tsx";
import { Tooltip, type TooltipLine } from "./Tooltip.tsx";
import { UpdateButton } from "./UpdateButton.tsx";

interface Props {
  current: NavPage;
  /** The open scope: its sidebar entry is current on the issues, and names the title row. */
  scope: Scope;
  onOpenScope: (scope: Scope) => void;
  /** The open saved view, when browsing issues through a saved view. */
  activeView: SavedView | null;
  /** Every saved view in the workspace. */
  savedViews: readonly SavedView[];
  /** Sidebar layout preferences persisted in state.db. */
  sidebarPrefs: SidebarPreferences;
  onToggleWorkspace: () => void;
  onToggleMore: () => void;
  onToggleModule: (module: OptionalModuleId) => void;
  onToggleProject: (id: string) => void;
  onOpenView: (view: SavedView) => void;
  onNewViewForProject: (projectId: string) => void;
  onEditView: (id: string) => void;
  onTogglePinView: (id: string) => void;
  onDeleteView: (id: string) => void;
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
  onNewIssue: () => void;
  onCommands: () => void;
  onAppearance: () => void;
  onSignOut: () => void;
  children: ReactNode;
}

/**
 * The frame of every signed-in page: a focused, project-centric sidebar on `bg/app` (brand menu +
 * quick actions, Inbox, collapsible & customizable Workspace with Views and More, expandable
 * Projects tree, minimal sync footer), and beside it the page's title row, content card and hint
 * bar.
 */
export function AppShell({
  current,
  scope,
  onOpenScope,
  activeView,
  savedViews,
  sidebarPrefs,
  onToggleWorkspace,
  onToggleMore,
  onToggleModule,
  onToggleProject,
  onOpenView,
  onNewViewForProject,
  onEditView,
  onTogglePinView,
  onDeleteView,
  appearanceOpen,
  keysOff,
  unread,
  busy,
  locked,
  sources,
  projects,
  unfiled,
  reorderNote,
  onNewProject,
  projectSync,
  onSyncProjects,
  onEditProject,
  onMoveProject,
  onReorderProjects,
  onDeleteProject,
  store,
  feed,
  onJump,
  onNewIssue,
  onCommands,
  onAppearance,
  onSignOut,
  children,
}: Props) {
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
  const [brandOpen, setBrandOpen] = useState(false);
  const [customizeOpen, setCustomizeOpen] = useState(false);
  const [ctxMenu, setCtxMenu] = useState<ContextMenuRequest | null>(null);
  const ctxOpener = useRef<HTMLElement | null>(null);
  const closeCtxMenu = useCallback(() => {
    setCtxMenu(null);
    ctxOpener.current?.focus();
  }, []);

  const entry = activeEntry(current, scope, activeView?.id ?? null);
  const page = (
    id: NavEntry,
    go: Jump | (() => void),
    label: string,
    icon: ReactNode,
    lines: readonly TooltipLine[],
    opts?: {
      extra?: ReactNode;
      disabled?: boolean;
      child?: boolean;
      moduleId?: OptionalModuleId;
    },
  ) => {
    const disabled = opts?.disabled ?? busy;
    const moduleId = opts?.moduleId;
    return (
      <Tooltip key={id} lines={lines} side="right">
        {(trigger) => (
          <button
            type="button"
            className={`sidebar-item hoverable${opts?.child ? " sidebar-child" : ""}`}
            data-entry={id}
            aria-current={entry === id ? "page" : undefined}
            disabled={disabled}
            {...trigger}
            onClick={typeof go === "function" ? go : () => onJump(go)}
            onContextMenu={
              moduleId === undefined
                ? undefined
                : (e: ReactMouseEvent<HTMLElement>) => {
                    e.preventDefault();
                    ctxOpener.current = e.currentTarget;
                    const hidden = isModuleHidden(sidebarPrefs, moduleId);
                    setCtxMenu({
                      label: `${label} sidebar options`,
                      entries: [
                        {
                          label: hidden ? "Show in Workspace" : "Move to More",
                          run: () => onToggleModule(moduleId),
                        },
                      ],
                      ...menuAt({ x: e.clientX, y: e.clientY }, undefined, {
                        width: window.innerWidth,
                        height: window.innerHeight,
                      }),
                    });
                  }
            }
          >
            {icon}
            <span className="sidebar-label">{label}</span>
            {opts?.extra}
          </button>
        )}
      </Tooltip>
    );
  };

  // G I, G L, G B, G T and G D go to the open scope, so only its entry names them.
  const scopeLines = (of: Scope, label: string): TooltipLine[] =>
    activeView === null && scopeKey(of) === scopeKey(scope)
      ? [
          { label, keys: chips("go.issues") },
          { label: "List", keys: chips("go.list") },
          { label: "Board", keys: chips("go.board") },
          { label: "Timeline", keys: chips("go.timeline") },
          { label: "Split", keys: chips("go.split") },
        ]
      : [{ label }];

  const renderOptionalModule = (id: OptionalModuleId, child = false): ReactNode => {
    switch (id) {
      case "all":
        return page(
          "all",
          () => onOpenScope({ kind: "all" }),
          PAGE_TITLES.issues,
          <IssuesIcon />,
          scopeLines({ kind: "all" }, PAGE_TITLES.issues),
          { child, moduleId: "all" },
        );
      case "prs":
        return page("prs", "prs", "Pull requests", <PullRequestsIcon />, [{ label: "Pull requests", keys: chips("go.prs") }], {
          child,
          moduleId: "prs",
        });
      case "actions":
        return page("actions", "actions", "Actions", <ActionsIcon />, [{ label: "Actions", keys: chips("go.actions") }], {
          child,
          moduleId: "actions",
        });
      case "releases":
        return page("releases", "releases", "Releases", <ReleasesIcon />, [{ label: "Releases", keys: chips("go.releases") }], {
          child,
          moduleId: "releases",
        });
      case "documents":
        return (
          <Tooltip key="documents" label="Documents arrive in milestone 11" side="right">
            {(trigger) => (
              <button
                type="button"
                className={`sidebar-item soon hoverable${child ? " sidebar-child" : ""}`}
                aria-disabled="true"
                {...trigger}
                onContextMenu={(e) => {
                  e.preventDefault();
                  ctxOpener.current = e.currentTarget;
                  const hidden = isModuleHidden(sidebarPrefs, "documents");
                  setCtxMenu({
                    label: "Documents sidebar options",
                    entries: [
                      {
                        label: hidden ? "Show in Workspace" : "Move to More",
                        run: () => onToggleModule("documents"),
                      },
                    ],
                    ...menuAt({ x: e.clientX, y: e.clientY }, undefined, {
                      width: window.innerWidth,
                      height: window.innerHeight,
                    }),
                  });
                }}
              >
                <DocumentsIcon />
                <span className="sidebar-label">Documents</span>
                <span className="sidebar-soon">Soon</span>
              </button>
            )}
          </Tooltip>
        );
    }
  };

  const visibleModules = visibleWorkspaceModules(sidebarPrefs);
  const hiddenModules = moreWorkspaceModules(sidebarPrefs);
  const moreHasCurrent = hiddenModules.some((m) => entry === m);
  const globalPinned = pinnedGlobalViews(savedViews);

  const openGlobalViewMenu = (view: SavedView, target: HTMLElement, pointer: { x: number; y: number } | null) => {
    ctxOpener.current = target;
    const box = target.getBoundingClientRect();
    setCtxMenu({
      label: `${view.name} actions`,
      entries: pinnedViewMenu({
        edit: () => onEditView(view.id),
        unpin: () => onTogglePinView(view.id),
        remove: () => onDeleteView(view.id),
      }),
      ...menuAt(pointer, pointer === null ? box : undefined, {
        width: window.innerWidth,
        height: window.innerHeight,
      }),
    });
  };

  const title =
    current === "issues"
      ? activeView !== null
        ? activeView.name
        : scopeTitle(scope, projects)
      : PAGE_TITLES[current];
  const viewContextLabel =
    current === "issues" && activeView !== null
      ? activeView.project_id !== null
        ? (projects.find((p) => p.id === activeView.project_id)?.name ?? PAGE_TITLES.issues)
        : PAGE_TITLES.issues
      : null;

  return (
    <div className="app-shell">
      <aside className="sidebar">
        <div className="brand">
          <BrandMenu
            open={brandOpen}
            onOpenChange={setBrandOpen}
            syncing={syncing}
            busy={busy}
            locked={locked}
            sourcesCurrent={current === "sources"}
            appearanceOpen={appearanceOpen}
            onSync={() => void syncNow.run()}
            onSources={() => onJump("sources")}
            onAppearance={onAppearance}
            onSignOut={onSignOut}
          />
          <div className="brand-actions">
            <Tooltip label="Commands" keys={chips("app.commands")} side="top">
              {(trigger) => (
                <button
                  type="button"
                  className="icon-button brand-action hoverable"
                  aria-label="Commands"
                  disabled={busy}
                  {...trigger}
                  onClick={onCommands}
                >
                  <CommandsIcon />
                </button>
              )}
            </Tooltip>
            <Tooltip label="New issue" keys={chips("list.create")} side="top">
              {(trigger) => (
                <button
                  type="button"
                  className="icon-button brand-action hoverable"
                  aria-label="New issue"
                  disabled={busy}
                  {...trigger}
                  onClick={onNewIssue}
                >
                  <PlusIcon />
                </button>
              )}
            </Tooltip>
          </div>
        </div>

        <nav aria-label="Primary" className="sidebar-nav sidebar-primary">
          {page("inbox", "inbox", "Inbox", <InboxIcon />, [{ label: "Inbox", keys: chips("go.inbox") }], {
            extra: unread > 0 && <span className="sidebar-count">{unread}</span>,
          })}
        </nav>

        <nav aria-label="Workspace" className="sidebar-nav sidebar-section">
          <div className="sidebar-heading-row">
            <button
              type="button"
              className="sidebar-section-toggle hoverable"
              aria-expanded={!sidebarPrefs.workspace_collapsed}
              disabled={busy}
              onClick={onToggleWorkspace}
            >
              <SidebarChevron expanded={!sidebarPrefs.workspace_collapsed} />
              <span className="sidebar-heading">Workspace</span>
            </button>
            <CustomizeWorkspaceMenu
              open={customizeOpen}
              onOpenChange={setCustomizeOpen}
              prefs={sidebarPrefs}
              disabled={busy}
              onToggleModule={onToggleModule}
            />
          </div>
          {!sidebarPrefs.workspace_collapsed && (
            <div className="sidebar-section-items">
              {page("views", "views", "Views", <ViewsIcon />, [{ label: "Views", keys: chips("go.views") }])}
              {globalPinned.length > 0 && (
                <div className="sidebar-tree-children" role="group" aria-label="Pinned views">
                  {globalPinned.map((view) => {
                    const vKey = viewEntryKey(view.id);
                    const summary = summarizeView(view).join(" · ");
                    return (
                      <Tooltip key={view.id} lines={[{ label: view.name }, { label: summary }]} side="right">
                        {(trigger) => (
                          <button
                            type="button"
                            className="sidebar-item sidebar-child hoverable"
                            data-entry={vKey}
                            aria-current={entry === vKey ? "page" : undefined}
                            disabled={busy}
                            {...trigger}
                            onClick={() => onOpenView(view)}
                            onContextMenu={(e) => {
                              e.preventDefault();
                              openGlobalViewMenu(view, e.currentTarget, { x: e.clientX, y: e.clientY });
                            }}
                            onKeyDown={(e) => {
                              if (!pressed(e, "list.menu")) return;
                              e.stopPropagation();
                              e.preventDefault();
                              openGlobalViewMenu(view, e.currentTarget, null);
                            }}
                          >
                            <SavedViewIcon icon={view.icon} color={view.color} />
                            <span className="sidebar-label">{view.name}</span>
                          </button>
                        )}
                      </Tooltip>
                    );
                  })}
                </div>
              )}
              {visibleModules.map((id) => renderOptionalModule(id))}
              {hiddenModules.length > 0 && (
                <div className="sidebar-more-group">
                  <button
                    type="button"
                    className="sidebar-item hoverable"
                    data-entry="workspace-more"
                    aria-expanded={sidebarPrefs.more_expanded}
                    aria-current={!sidebarPrefs.more_expanded && moreHasCurrent ? "page" : undefined}
                    disabled={busy}
                    onClick={onToggleMore}
                  >
                    <MoreIcon />
                    <span className="sidebar-label">More</span>
                    <SidebarChevron expanded={sidebarPrefs.more_expanded} />
                  </button>
                  {sidebarPrefs.more_expanded && (
                    <div className="sidebar-tree-children" role="group" aria-label="More workspace modules">
                      {hiddenModules.map((id) => renderOptionalModule(id, true))}
                    </div>
                  )}
                </div>
              )}
            </div>
          )}
        </nav>

        <SidebarProjects
          projects={projects}
          savedViews={savedViews}
          activeViewId={activeView?.id ?? null}
          collapsedProjects={sidebarPrefs.collapsed_projects}
          unfiled={unfiled}
          scope={scope}
          onIssues={current === "issues"}
          busy={busy}
          lines={scopeLines}
          note={reorderNote}
          onOpenScope={onOpenScope}
          onToggleProject={onToggleProject}
          onOpenView={onOpenView}
          onNewViewForProject={onNewViewForProject}
          onEditView={onEditView}
          onUnpinView={onTogglePinView}
          onDeleteView={onDeleteView}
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
            <span className="spacer" />
            <UpdateButton />
          </div>
        </div>
        <ContextMenu request={ctxMenu} onClose={closeCtxMenu} />
      </aside>
      <div className="app-page">
        <header className="app-title">
          <div className="app-title-left">
            <h1>{title}</h1>
            {viewContextLabel !== null && <span className="app-title-context">{viewContextLabel}</span>}
          </div>
          {current === "issues" && activeView !== null && (
            <div className="app-title-actions">
              <Tooltip label={activeView.pinned ? "Unpin from sidebar" : "Pin to sidebar"} side="top">
                {(trigger) => (
                  <button
                    type="button"
                    className={`icon-button hoverable${activeView.pinned ? " pinned" : ""}`}
                    aria-label={activeView.pinned ? "Unpin view from sidebar" : "Pin view to sidebar"}
                    aria-pressed={activeView.pinned}
                    disabled={busy}
                    onClick={() => onTogglePinView(activeView.id)}
                    {...trigger}
                  >
                    <PinIcon />
                  </button>
                )}
              </Tooltip>
            </div>
          )}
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

/** The workspace header menu behind "pard": Sync now, Sources, Appearance and Sign out. */
function BrandMenu({
  open,
  onOpenChange,
  syncing,
  busy,
  locked,
  sourcesCurrent,
  appearanceOpen,
  onSync,
  onSources,
  onAppearance,
  onSignOut,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  syncing: boolean;
  busy: boolean;
  locked: boolean;
  sourcesCurrent: boolean;
  appearanceOpen: boolean;
  onSync: () => void;
  onSources: () => void;
  onAppearance: () => void;
  onSignOut: () => void;
}) {
  const container = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const [at, setAt] = useState(0);

  const items = useMemo(
    () => [
      {
        id: "sync",
        label: syncing ? "Syncing…" : "Sync now",
        icon: <SyncIcon />,
        shortcut: chips("app.sync"),
        disabled: busy,
        current: false,
        run: onSync,
      },
      {
        id: "sources",
        label: "Sources",
        icon: <SourcesIcon />,
        shortcut: chips("app.sources"),
        disabled: locked,
        current: sourcesCurrent,
        run: onSources,
      },
      {
        id: "appearance",
        label: "Appearance",
        icon: <AppearanceIcon />,
        shortcut: undefined,
        disabled: busy,
        current: appearanceOpen,
        run: onAppearance,
      },
      {
        id: "signout",
        label: "Sign out",
        icon: <SignOutIcon />,
        shortcut: undefined,
        disabled: locked,
        current: false,
        separatorBefore: true,
        run: onSignOut,
      },
    ],
    [syncing, busy, locked, sourcesCurrent, appearanceOpen, onSync, onSources, onAppearance, onSignOut],
  );

  const close = useCallback(
    (restoreFocus = true) => {
      onOpenChange(false);
      if (restoreFocus) trigger.current?.focus();
    },
    [onOpenChange],
  );

  useLayoutEffect(() => {
    if (!open) return;
    const onDown = (e: PointerEvent) => {
      if (e.target instanceof Node && !container.current?.contains(e.target)) close(false);
    };
    const onKey = (e: KeyboardEvent) => {
      if (pressed(e, "menu.close")) {
        e.preventDefault();
        e.stopPropagation();
        close(true);
      }
    };
    window.addEventListener("pointerdown", onDown, true);
    window.addEventListener("keydown", onKey, true);
    return () => {
      window.removeEventListener("pointerdown", onDown, true);
      window.removeEventListener("keydown", onKey, true);
    };
  }, [open, close]);

  const panel = useRef<HTMLDivElement>(null);
  usePanelPlacement(open, trigger, panel, "start");

  useLayoutEffect(() => {
    if (!open) return;
    container.current?.querySelectorAll<HTMLElement>('[role="menuitem"]')[at]?.focus();
  }, [open, at]);

  const onMenuKey = (e: ReactKeyboardEvent) => {
    e.stopPropagation();
    if (pressed(e, "menu.down", "menu.up")) {
      e.preventDefault();
      const step = pressed(e, "menu.down") ? 1 : -1;
      setAt((n) => (n + step + items.length) % items.length);
    } else if (pressed(e, "menu.choose", "menu.toggle")) {
      e.preventDefault();
      const chosen = items[at];
      if (chosen && !chosen.disabled) {
        onOpenChange(false);
        chosen.run();
      }
    } else if (pressed(e, "menu.close")) {
      e.preventDefault();
      close(true);
    }
  };

  return (
    <div ref={container} className="brand-menu-wrap">
      <button
        ref={trigger}
        type="button"
        className="brand-menu-trigger hoverable"
        aria-haspopup="menu"
        aria-expanded={open}
        aria-label="pard menu"
        disabled={locked}
        onClick={() => {
          setAt(0);
          onOpenChange(!open);
        }}
      >
        <PardMark />
        <span className="brand-name">pard</span>
        <SidebarChevron expanded={open} />
      </button>
      {open && (
        <div ref={panel} className="sidebar-popover surface" role="menu" aria-label="App menu" onKeyDown={onMenuKey}>
          {items.map((item, idx) => (
            <div key={item.id}>
              {item.separatorBefore && <div className="sidebar-popover-sep" role="separator" />}
              <div
                role="menuitem"
                tabIndex={idx === at ? 0 : -1}
                aria-disabled={item.disabled || undefined}
                aria-busy={item.id === "sync" ? syncing : undefined}
                aria-current={item.current ? "page" : undefined}
                className={`sidebar-popover-item${idx === at ? " active" : ""}${item.disabled ? " disabled" : ""}`}
                onMouseEnter={() => setAt(idx)}
                onClick={() => {
                  if (item.disabled) return;
                  onOpenChange(false);
                  item.run();
                }}
              >
                {item.icon}
                <span className="sidebar-popover-label">{item.label}</span>
                {item.shortcut && <KeyChips keys={item.shortcut} />}
              </div>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

/** Popover attached to the Workspace heading: lets the user move optional modules into/out of More. */
function CustomizeWorkspaceMenu({
  open,
  onOpenChange,
  prefs,
  disabled,
  onToggleModule,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  prefs: SidebarPreferences;
  disabled: boolean;
  onToggleModule: (module: OptionalModuleId) => void;
}) {
  const container = useRef<HTMLDivElement>(null);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const [at, setAt] = useState(0);

  const close = useCallback(
    (restoreFocus = true) => {
      onOpenChange(false);
      if (restoreFocus) triggerRef.current?.focus();
    },
    [onOpenChange],
  );

  useLayoutEffect(() => {
    if (!open) return;
    const onDown = (e: PointerEvent) => {
      if (e.target instanceof Node && !container.current?.contains(e.target)) close(false);
    };
    const onKey = (e: KeyboardEvent) => {
      if (pressed(e, "menu.close")) {
        e.preventDefault();
        e.stopPropagation();
        close(true);
      }
    };
    window.addEventListener("pointerdown", onDown, true);
    window.addEventListener("keydown", onKey, true);
    return () => {
      window.removeEventListener("pointerdown", onDown, true);
      window.removeEventListener("keydown", onKey, true);
    };
  }, [open, close]);

  const panel = useRef<HTMLDivElement>(null);
  usePanelPlacement(open, triggerRef, panel, "end");

  useLayoutEffect(() => {
    if (!open) return;
    container.current?.querySelectorAll<HTMLElement>('[role="menuitemcheckbox"]')[at]?.focus();
  }, [open, at]);

  const onMenuKey = (e: ReactKeyboardEvent) => {
    e.stopPropagation();
    if (pressed(e, "menu.down", "menu.up")) {
      e.preventDefault();
      const step = pressed(e, "menu.down") ? 1 : -1;
      setAt((n) => (n + step + OPTIONAL_MODULE_ORDER.length) % OPTIONAL_MODULE_ORDER.length);
    } else if (pressed(e, "menu.choose", "menu.toggle")) {
      e.preventDefault();
      const mod = OPTIONAL_MODULE_ORDER[at];
      if (mod) onToggleModule(mod);
    } else if (pressed(e, "menu.close")) {
      e.preventDefault();
      close(true);
    }
  };

  return (
    <div ref={container} className="sidebar-customize-wrap">
      <Tooltip label="Customize workspace" side="right">
        {(trigger) => (
          <button
            ref={triggerRef}
            type="button"
            className="icon-button sidebar-add hoverable"
            aria-label="Customize workspace"
            aria-haspopup="menu"
            aria-expanded={open}
            disabled={disabled}
            onClick={() => {
              setAt(0);
              onOpenChange(!open);
            }}
            {...trigger}
          >
            <CustomizeIcon />
          </button>
        )}
      </Tooltip>
      {open && (
        <div ref={panel} className="sidebar-popover sidebar-customize-popover surface" role="menu" aria-label="Workspace modules" onKeyDown={onMenuKey}>
          <div className="sidebar-popover-heading">Show in Workspace</div>
          {OPTIONAL_MODULE_ORDER.map((id, idx) => {
            const visible = !isModuleHidden(prefs, id);
            return (
              <div
                key={id}
                role="menuitemcheckbox"
                aria-checked={visible}
                tabIndex={idx === at ? 0 : -1}
                className={`sidebar-popover-item${idx === at ? " active" : ""}`}
                onMouseEnter={() => setAt(idx)}
                onClick={() => onToggleModule(id)}
              >
                <span className="sidebar-popover-label">{OPTIONAL_MODULE_LABELS[id]}</span>
                <span className="sidebar-popover-check" aria-hidden="true">
                  {visible && <CheckMarkIcon />}
                </span>
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}

const NO_FAILURES: readonly string[] = [];

/** The card above the sync footer: the failed reads. Nothing to say, no card. */
function NoticeCard({ failures, problem }: {
  failures: readonly string[];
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
