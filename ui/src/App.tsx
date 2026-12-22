import { Appearance } from "./screens/Appearance.tsx";
import { loadCatalogue } from "./icons/icon-catalogue.ts";
import { applyAppearance, DEFAULT_APPEARANCE, type AppearanceView } from "./themes/appearance.ts";
import { CommandPalette } from "./screens/CommandPalette.tsx";
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { commands, events, type AppInfo, type PriorityIconsView, type SourcesView } from "./ipc/bindings.ts";
import { problemText, useEvent } from "./ipc/use-event.ts";
import { SignIn } from "./screens/SignIn.tsx";
import { EmptyState } from "./screens/EmptyState.tsx";
import { Sources } from "./screens/Sources.tsx";
import { Main, type SyncFeed } from "./screens/Main.tsx";
import { AppShell } from "./screens/AppShell.tsx";
import { activePage } from "./screens/app-shell.ts";
import { openScope, scopeFor, type Scope } from "./screens/scope.ts";
import { unreadCount } from "./screens/inbox.ts";
import { Inbox } from "./screens/Inbox.tsx";
import type { ReleaseFocus } from "./screens/releases.ts";
import { Actions } from "./screens/Actions.tsx";
import type { RunFocus } from "./screens/actions.ts";
import { isEmpty } from "./screens/sources-list.ts";
import { ProjectDialogs } from "./screens/ProjectDialogs.tsx";
import { unfiledOpenCount } from "./screens/sidebar-projects.ts";
import { useProjects } from "./screens/use-projects.ts";
import { useSidebarPrefs } from "./screens/use-sidebar-prefs.ts";
import { useViews } from "./screens/use-views.ts";
import { Views } from "./screens/Views.tsx";
import { ViewEditor } from "./screens/ViewEditor.tsx";
import { viewOfLayout, viewScope, type SavedView, type ViewFilters, type ViewLayout } from "./screens/saved-views.ts";
import { ProjectCopyDialog } from "./screens/ProjectCopyDialog.tsx";
import { useProjectCopy } from "./screens/use-project-copy.ts";
import { useStore } from "./store/use-store.ts";
import { followKey, issueById, issueByKey, issueKey } from "./store/store.ts";
import { PullRequests } from "./screens/PullRequests.tsx";
import { leaveGuards } from "./screens/leave-guard.ts";
import { GO_TIMEOUT_MS, goKey, isTyping, type Jump } from "./shortcuts/go.ts";
import { pressed } from "./shortcuts/registry.ts";
import { viewOfJump, type ViewId } from "./screens/ViewSwitcher.tsx";
import { syncNow } from "./screens/SyncNowButton.tsx";

type Screen =
  | { name: "starting" }
  | { name: "signed-out"; problem: string | null }
  | { name: "sources"; current: SourcesView }
  | { name: "main"; current: SourcesView }
  | { name: "actions"; current: SourcesView };

const EMPTY_FEED: SyncFeed = { last: null, changedIds: 0, initial: [] };
const NO_REPOS: readonly string[] = [];

export function App() {
  const [appearance, setAppearance] = useState(DEFAULT_APPEARANCE);
  const [editing, setEditing] = useState(false);
  const [fonts, setFonts] = useState<string[]>([]);
  const [problem, setProblem] = useState<string | null>(null);
  // Every Keyline icon a project or a view can wear, on its own chunk, after the first paint.
  useEffect(() => {
    void loadCatalogue();
  }, []);
  useEffect(() => {
    let active = true;
    commands.appearance().then((saved) => {
      if (!active) return;
      const resolved = applyAppearance(saved);
      setAppearance({ ...saved, theme: resolved.theme.name, themes: resolved.validUserThemes });
      if (resolved.rejectedThemes.length) setProblem("Some saved themes failed validation and were skipped.");
    }, (error: unknown) => { if (active) setProblem(problemText(error)); });
    return () => { active = false; };
  }, []);
  const openAppearance = () => {
    setEditing(true);
    commands.systemFonts().then(setFonts, (error: unknown) => setProblem(problemText(error)));
  };
  const save = async (next: AppearanceView) => {
    await commands.setAppearance(next);
    setAppearance(next);
  };
  return (
    <>
      {problem && <div role="alert" className="problem">{problem}
        <button type="button" className="button" onClick={() => setProblem(null)}>Dismiss</button>
      </div>}
      <Workspace appearanceOpen={editing} openAppearance={openAppearance} themeName={appearance.theme} />
      <Appearance open={editing} appearance={appearance} systemFonts={fonts}
        onSave={save} onClose={() => setEditing(false)} />
    </>
  );
}

function Workspace({ appearanceOpen, openAppearance, themeName }: {
  appearanceOpen: boolean;
  openAppearance: () => void;
  themeName: string;
}) {
  const [info, setInfo] = useState<AppInfo | null>(null);
  const [screen, setScreen] = useState<Screen>({ name: "starting" });
  // Bumped on every new sign-in problem so the sign-in screen starts over.
  const [attempt, setAttempt] = useState(0);
  // Kept here so it survives a visit to the sources screen.
  const [feed, setFeed] = useState<SyncFeed>(EMPTY_FEED);

  // The priority icon style, read once from the engine's preferences; lines until it answers.
  const [priorityIcons, setPriorityIcons] = useState<PriorityIconsView>("Lines");
  useEffect(() => {
    commands.priorityIcons().then(setPriorityIcons, () => {});
  }, []);
  const changePriorityIcons = useCallback((icons: PriorityIconsView) => {
    setPriorityIcons(icons);
    commands.setPriorityIcons(icons).catch(() => {});
  }, []);

  // Signed in: the first run goes to the picker, a later one straight to the main screen.
  const enter = useCallback(async () => {
    try {
      const current = await commands.sources();
      setScreen(isEmpty(current) ? { name: "sources", current } : { name: "main", current });
    } catch (e) {
      setScreen({ name: "signed-out", problem: problemText(e) });
    }
  }, []);

  useEffect(() => {
    commands.appInfo().then(setInfo, () => {});
    commands.authState().then(
      (signedIn) => (signedIn ? enter() : setScreen({ name: "signed-out", problem: null })),
      (e: unknown) => setScreen({ name: "signed-out", problem: problemText(e) }),
    );
  }, [enter]);

  // The store lives while signed in with sources, across visits to the sources screen; new
  // sources load it again.
  const chosen = screen.name === "main" || screen.name === "sources" || screen.name === "actions" ? screen.current : null;
  const store = useStore(chosen === null || isEmpty(chosen) ? null : JSON.stringify(chosen));

  useEvent(events.authChanged, (auth) => {
    if (auth.signed_in) {
      // Only the sign-in screen waits for this; elsewhere the user is already in.
      if (screen.name === "signed-out") void enter();
    } else {
      setAttempt((n) => n + 1);
      setScreen({ name: "signed-out", problem: auth.problem ?? null });
    }
  });
  useEvent(events.syncStatus, (last) => setFeed((f) => ({ ...f, last })));
  useEvent(events.initialReadProgress, (p) => setFeed((f) => ({ ...f, initial: p.reads })));
  useEvent(events.changed, (c) => setFeed((f) => ({ ...f, changedIds: f.changedIds + c.ids.length })));

  // New issues GitHub confirmed: their temporary id, and GitHub's `node_id`.
  const [renamed, setRenamed] = useState<ReadonlyMap<string, string>>(new Map());
  useEvent(events.issueCreated, (c) => setRenamed((m) => new Map(m).set(c.temporary_id, c.node_id)));
  const follow = useCallback((key: string) => followKey(store.store, key, renamed), [store.store, renamed]);

  // The scope picked in the sidebar or the palette; `null` until then (`openScope`).
  const [pickedScope, setPickedScope] = useState<Scope | null>(null);

  // The issue open in the detail, by key; `null` shows the list.
  const [openKey, setOpenKey] = useState<string | null>(null);
  const closeIssue = useCallback(() => leaveGuards.leave(() => setOpenKey(null)), []);
  // An open issue a `changed` patch removed from the store: back to the list. A new issue GitHub
  // confirmed stays open under its real key.
  if (openKey !== null && store.loaded) {
    const now = follow(openKey);
    if (now !== openKey) setOpenKey(now ?? null);
  }

  const pardProjects = store.store.pardProjects;
  const savedViews = store.store.savedViews;
  const chosenRepos = chosen?.repos ?? NO_REPOS;
  const scope = useMemo(() => openScope(pickedScope, pardProjects), [pickedScope, pardProjects]);
  const sidebarPrefs = useSidebarPrefs();
  const [activeViewId, setActiveViewId] = useState<string | null>(null);
  const [viewNonce, setViewNonce] = useState(0);
  const [createNonce, setCreateNonce] = useState(0);
  const activeView = useMemo(
    () => (activeViewId === null ? null : (savedViews.find((v) => v.id === activeViewId) ?? null)),
    [activeViewId, savedViews],
  );
  const unfiled = useMemo(
    () => unfiledOpenCount([...store.store.issues.values()], pardProjects, chosenRepos),
    [store.store.issues, pardProjects, chosenRepos],
  );
  // An issue opened from a link, the Inbox or a pull request may be outside the open scope.
  const showIssueInScope = useCallback(
    (key: string) => {
      const issue = issueByKey(store.store, key);
      if (issue !== undefined) {
        const next = scopeFor(scope, pardProjects, chosenRepos, issue);
        if (next !== scope) {
          setPickedScope(next);
          setActiveViewId(null);
        }
      }
      setOpenKey(key);
    },
    [store.store, scope, pardProjects, chosenRepos],
  );
  const openIssueInScope = useCallback(
    (key: string) => {
      if (key === openKey) showIssueInScope(key);
      else leaveGuards.leave(() => showIssueInScope(key));
    },
    [openKey, showIssueInScope],
  );

  // The pull requests screen (`G P`) and the PR open in its detail, by key.
  const [prs, setPrs] = useState(false);
  const [openPr, setOpenPr] = useState<string | null>(null);
  // The open PR lands on its checks: an Inbox check alert opened it.
  const [prChecks, setPrChecks] = useState(false);
  // The run an Inbox alert opened on the Actions screen; a new object each time it is opened.
  const [runFocus, setRunFocus] = useState<RunFocus | null>(null);
  const closePr = useCallback(() => leaveGuards.leave(() => setOpenPr(null)), []);
  const [viewer, setViewer] = useState<string | null>(null);
  const signedIn = screen.name === "main" || screen.name === "sources";
  useEffect(() => {
    if (!signedIn) return;
    let active = true;
    commands.viewer().then((login) => active && setViewer(login), () => {});
    return () => {
      active = false;
    };
  }, [signedIn]);
  const openPrFromIssue = useCallback((key: string, checks = false) => {
    leaveGuards.leave(() => {
      setPrs(true);
      setPrChecks(checks);
      setOpenPr(key);
    });
  }, []);
  const openIssueFromPr = useCallback(
    (nodeId: string) => {
      const issue = issueById(store.store, nodeId);
      if (issue === undefined) return;
      leaveGuards.leave(() => {
        setPrs(false);
        showIssueInScope(issueKey(issue));
      });
    },
    [store.store, showIssueInScope],
  );

  // G followed by a letter jumps between screens (src/shortcuts/go.ts).
  // How the issues are shown: the list, the board, the timeline or the split (`ViewSwitcher`).
  const [view, setView] = useState<ViewId>("list");
  // The Inbox in place of the issue list (`G N`).
  const [inbox, setInbox] = useState(false);
  const [viewsOpen, setViewsOpen] = useState(false);
  const [releasesOpen, setReleasesOpen] = useState(false);
  // The release an Inbox row opened; a new object each time so opening it again selects it again.
  const [releaseFocus, setReleaseFocus] = useState<ReleaseFocus | null>(null);
  const [sourcePalette, setSourcePalette] = useState(false);
  // The issue list's palette, kept here so the sidebar opens it too.
  const [palette, setPalette] = useState(false);
  // A dialog or a menu of the main screen holds the keys.
  const [busy, setBusy] = useState(false);
  const unread = useMemo(() => unreadCount(store.store), [store.store]);
  const jump = (to: Jump) => leaveGuards.leave(() => show(to));
  const show = (to: Jump) => {
    if (screen.name !== "main" && screen.name !== "sources" && screen.name !== "actions") return;
    setReleaseFocus(null);
    setRunFocus(null);
    setPrChecks(false);
    setPalette(false);
    if (to === "inbox") {
      setInbox(true);
      setViewsOpen(false);
      setPrs(false);
      setOpenPr(null);
      setOpenKey(null);
      if (screen.name !== "main" && !isEmpty(screen.current)) setScreen({ name: "main", current: screen.current });
    } else if (to === "views") {
      setInbox(false);
      setPrs(false);
      setViewsOpen(true);
      setReleasesOpen(false);
      setOpenPr(null);
      setOpenKey(null);
      if (screen.name !== "main" && !isEmpty(screen.current)) setScreen({ name: "main", current: screen.current });
    } else if (to === "actions") {
      if (!isEmpty(screen.current)) setScreen({ name: "actions", current: screen.current });
    } else if (to !== "sources") {
      setInbox(false);
      setViewsOpen(false);
      setPrs(to === "prs");
      setOpenPr(null);
      if (to !== "prs") {
        setView(viewOfJump(to));
        setReleasesOpen(to === "releases");
      }
      setOpenKey(null);
      if (screen.name !== "main" && !isEmpty(screen.current)) setScreen({ name: "main", current: screen.current });
    } else if (screen.name !== "sources") {
      setScreen({ name: "sources", current: screen.current });
    }
  };
  // A Project entry or "All issues": its issues, in the view that was on.
  const openScopeIssues = (next: Scope) => leaveGuards.leave(() => {
    setActiveViewId(null);
    setPickedScope(next);
    if (next.kind === "project") sidebarPrefs.ensureProjectExpanded(next.id);
    jump(view === "list" ? "issues" : view);
  });
  const openSavedView = (savedView: SavedView) => leaveGuards.leave(() => {
    const target = viewScope(savedView, pardProjects);
    setPickedScope(target);
    setActiveViewId(savedView.id);
    setViewNonce((n) => n + 1);
    if (savedView.project_id !== null) sidebarPrefs.ensureProjectExpanded(savedView.project_id);
    const opens = viewOfLayout(savedView.layout);
    jump(opens === "list" ? "issues" : opens);
  });
  const openSavedViewById = (id: string) => {
    const found = savedViews.find((v) => v.id === id);
    if (found) openSavedView(found);
  };
  const openNewIssueFromShell = () => leaveGuards.leave(() => {
    if (screen.name !== "main" || inbox || prs || viewsOpen || releasesOpen) {
      jump(view === "list" ? "issues" : view);
    }
    setCreateNonce((n) => n + 1);
  });

  // Pard projects (ADR-0013): the editor, the delete question and the order live in one hook.
  const projects = useProjects({
    store,
    scope,
    pickScope: (next) => {
      setActiveViewId(null);
      setPickedScope(next);
    },
    openProject: (id) => openScopeIssues({ kind: "project", id }),
    openSources: () => jump("sources"),
  });
  const views = useViews({
    store,
    activeViewId,
    onOpenView: openSavedView,
    onCloseDeletedView: () => setActiveViewId(null),
    onEnsureProjectExpanded: sidebarPrefs.ensureProjectExpanded,
  });
  const copy = useProjectCopy();
  const modal = projects.modal || copy.open || views.modal;
  // A dialog over the app holds the keys: the pages, the shell and the go keys all wait for it.
  const keysOff = appearanceOpen || modal;
  const projectCommands = { ...projects.commands, onCopyPlanning: copy.show };
  // `busy`: a question or an editor open on the page keeps it, as it keeps the sidebar.
  useGoKeys(!keysOff && !busy && (screen.name === "main" || screen.name === "sources" || screen.name === "actions"), jump);
  useLayoutEffect(() => {
    if (screen.name !== "sources" || keysOff) return;
    const shortcut = (event: KeyboardEvent) => {
      if (!pressed(event, "app.commands") || event.defaultPrevented) return;
      event.preventDefault();
      setSourcePalette(true);
    };
    window.addEventListener("keydown", shortcut);
    return () => window.removeEventListener("keydown", shortcut);
  }, [screen.name, keysOff]);

  useRefreshKey(screen.name === "main" || screen.name === "sources" || screen.name === "actions");

  const signOut = () => leaveGuards.leave(() => void leaveAccount());
  const leaveAccount = async () => {
    await commands.signOut().catch(() => {});
    setPalette(false);
    setAttempt((n) => n + 1);
    setFeed(EMPTY_FEED);
    setScreen({ name: "signed-out", problem: null });
  };

  if (screen.name === "starting") {
    return (
      <main className="screen" aria-busy="true">
        <EmptyState title="Starting pard" text="Checking your account." />
      </main>
    );
  }
  if (screen.name === "signed-out") return <SignIn key={attempt} info={info} problem={screen.problem} />;

  const current = activePage({ screen: screen.name, inbox, prs, viewsOpen, releasesOpen });
  // Commands, from the sidebar: the palette of this page, or the issue list's when it has none.
  const openCommands = () => leaveGuards.leave(() => {
    if (screen.name === "sources") {
      setSourcePalette(true);
      return;
    }
    if (current === "issues") {
      setPalette(true);
      return;
    }
    jump("issues");
    // Once the list is up and has the keys, so closing the palette gives them back to it.
    requestAnimationFrame(() => setPalette(true));
  });
  const shell = (page: ReactNode) => (
    <>
    <AppShell
      current={current}
      scope={scope}
      onOpenScope={openScopeIssues}
      activeView={activeView}
      savedViews={savedViews}
      sidebarPrefs={sidebarPrefs.prefs}
      onToggleWorkspace={sidebarPrefs.toggleWorkspace}
      onToggleMore={sidebarPrefs.toggleMore}
      onToggleModule={sidebarPrefs.toggleModule}
      onToggleProject={sidebarPrefs.toggleProject}
      onOpenView={openSavedView}
      onNewViewForProject={(projectId) => views.newView({ projectId, pinned: true })}
      onEditView={views.editView}
      onTogglePinView={views.togglePin}
      onDeleteView={views.remove}
      appearanceOpen={appearanceOpen}
      keysOff={keysOff}
      unread={unread}
      busy={(screen.name === "main" && busy) || modal}
      locked={modal}
      sources={screen.current}
      projects={pardProjects}
      unfiled={unfiled}
      reorderNote={projects.note}
      onNewProject={projects.newProject}
      projectSync={store.store.projectSync}
      onSyncProjects={projects.sync.show}
      onEditProject={projects.editProject}
      onMoveProject={projects.move}
      onReorderProjects={projects.reorder}
      onDeleteProject={projects.askDelete}
      store={store}
      feed={feed}
      onJump={jump}
      onNewIssue={openNewIssueFromShell}
      onCommands={openCommands}
      onAppearance={openAppearance}
      onSignOut={signOut}
    >
      {page}
    </AppShell>
    <ProjectDialogs
      projects={projects}
      chosen={chosenRepos}
      issues={[...store.store.issues.values()]}
      login={viewer}
      onOpenSources={projects.editorToSources}
    />
    {views.editor !== null && (
      <ViewEditor
        seed={views.editor}
        projects={pardProjects}
        repos={chosenRepos}
        store={store.store}
        onSaved={views.saved}
        onClose={views.closeEditor}
      />
    )}
    {copy.open && (
      <ProjectCopyDialog
        copy={copy}
        planning={[...store.store.planning.values()]}
        onOpenSources={() => {
          copy.hide();
          jump("sources");
        }}
      />
    )}
    </>
  );

  switch (screen.name) {
    case "sources": {
      const sources = (
        <>
          <Sources
            initial={screen.current}
            viewer={viewer}
            pardProjects={pardProjects}
            onSaved={(current) => setScreen({ name: "main", current })}
            onBack={isEmpty(screen.current) ? null : () => setScreen({ name: "main", current: screen.current })}
            onCopy={copy.show}
            keysOff={keysOff}
          />
          <CommandPalette
            open={sourcePalette}
            onClose={() => setSourcePalette(false)}
            context={{
              screen: "sources",
              activeIssueKey: null,
              selectedCount: 0,
              priorityIcons,
              themeName,
              projects: isEmpty(screen.current) ? undefined : pardProjects.map((p) => ({ id: p.id, title: p.name })),
              views: isEmpty(screen.current) ? undefined : savedViews.map((v) => ({ id: v.id, title: v.name })),
              unfiled: unfiled > 0,
            }}
            navigation={{
              onGoToIssues: isEmpty(screen.current) ? undefined : () => jump("issues"),
              onGoToBoard: isEmpty(screen.current) ? undefined : () => jump("board"),
              onGoToReleases: isEmpty(screen.current) ? undefined : () => jump("releases"),
              onGoToSources: undefined,
              onOpenScope: isEmpty(screen.current) ? undefined : openScopeIssues,
            }}
            actions={{
              ...projectCommands,
              onGoToViews: isEmpty(screen.current) ? undefined : () => jump("views"),
              onOpenView: isEmpty(screen.current) ? undefined : openSavedViewById,
              onNewView: isEmpty(screen.current) ? undefined : () => views.newView(),
              onCopyPlanning: isEmpty(screen.current) ? undefined : copy.show,
              onSyncNow: isEmpty(screen.current) ? undefined : () => void syncNow.run(),
              onSetPriorityIcons: changePriorityIcons,
              onChangeTheme: openAppearance,
              onOpenAppearance: openAppearance,
              onSignOut: signOut,
            }}
          />
        </>
      );
      // The first setup, with nothing chosen yet, has the whole window.
      return isEmpty(screen.current) ? sources : shell(sources);
    }
    case "actions":
      return shell(
        <Actions
          sources={screen.current}
          store={store.store}
          lastSync={feed.last}
          focus={runFocus}
          keysOff={keysOff}
          onBack={() => setScreen({ name: "main", current: screen.current })}
        />,
      );
    case "main":
      if (inbox) {
        return shell(
          <Inbox
            store={store}
            keysOff={keysOff}
            onBack={() => setInbox(false)}
            onOpenIssue={(key) => {
              setInbox(false);
              openIssueInScope(key);
            }}
            onOpenPr={(key, checks) => {
              setInbox(false);
              setPrs(true);
              setOpenPr(key);
              setPrChecks(checks);
            }}
            onOpenRun={(repo, runKey, attempt) => {
              setInbox(false);
              setRunFocus({ repo, runKey, attempt });
              setScreen({ name: "actions", current: screen.current });
            }}
            onOpenRelease={(repo, releaseId) => {
              setInbox(false);
              setView("list");
              setOpenKey(null);
              setReleaseFocus({ repo, releaseId });
              setReleasesOpen(true);
            }}
          />,
        );
      }
      if (prs) {
        return shell(
          <div className="page">
            <div className="workspace">
              <PullRequests
                store={store.store}
                loaded={store.loaded}
                viewer={viewer}
                open={openPr}
                focusChecks={prChecks}
                onOpen={(key) => {
                  const open = () => {
                    setPrChecks(false);
                    setOpenPr(key);
                  };
                  if (key === openPr) open();
                  else leaveGuards.leave(open);
                }}
                onClose={closePr}
                onOpenIssue={openIssueFromPr}
                keysOff={keysOff}
              />
            </div>
          </div>,
        );
      }
      if (viewsOpen) {
        return shell(
          <Views
            views={savedViews}
            projects={pardProjects}
            repos={chosenRepos}
            store={store.store}
            note={views.note}
            keysOff={keysOff}
            onOpenView={openSavedView}
            onNewView={() => views.newView({ projectId: scope.kind === "project" ? scope.id : null, pinned: scope.kind === "project" })}
            onEditView={views.editView}
            onTogglePin={views.togglePin}
            onDeleteView={views.remove}
          />,
        );
      }
      return shell(
        <Main
          onOpenPr={openPrFromIssue}
          viewer={viewer}
          themeName={themeName}
          onAppearance={openAppearance}
          view={view}
          onViewChange={setView}
          releasesOpen={releasesOpen}
          releaseFocus={releaseFocus}
          palette={palette}
          onPaletteChange={setPalette}
          onBusyChange={setBusy}
          sources={screen.current}
          feed={feed}
          store={store}
          onOpenSources={() => jump("sources")}
          onGoToReleases={() => jump("releases")}
          onSignOut={signOut}
          scope={scope}
          onOpenScope={openScopeIssues}
          projects={pardProjects}
          unfiled={unfiled > 0}
          keysOff={keysOff}
          projectCommands={projectCommands}
          openIssue={openKey}
          onOpenIssue={openIssueInScope}
          onCloseIssue={closeIssue}
          priorityIcons={priorityIcons}
          onPriorityIcons={changePriorityIcons}
          follow={follow}
          activeView={activeView}
          viewNonce={viewNonce}
          createNonce={createNonce}
          savedViews={savedViews}
          onGoToViews={() => jump("views")}
          onOpenView={openSavedViewById}
          onNewView={() => views.newView({ projectId: scope.kind === "project" ? scope.id : null, pinned: scope.kind === "project" })}
          onSaveCurrentView={(layout: ViewLayout, filters: ViewFilters) =>
            views.newView({
              projectId: scope.kind === "project" ? scope.id : null,
              pinned: scope.kind === "project",
              layout,
              filters,
            })
          }
          onUpdateActiveView={views.updateViewDirect}
        />,
      );
  }
}

/**
 * `Ctrl+R` / `Cmd+R` syncs now while `active` (signed in, Issue #33). The webview's reload is
 * always prevented: it would drop the open screen and the drafts in memory.
 */
function useRefreshKey(active: boolean) {
  useLayoutEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!pressed(e, "app.sync")) return;
      e.preventDefault();
      if (active && !e.repeat) void syncNow.run();
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [active]);
}

/** Listens for `G` + letter while `active`; a `G` waits `GO_TIMEOUT_MS` for its letter. */
function useGoKeys(active: boolean, onJump: (to: Jump) => void) {
  const pending = useRef(false);
  // The latest handler, so a render between `G` and its letter does not drop the `G`.
  const latest = useRef(onJump);
  useLayoutEffect(() => {
    latest.current = onJump;
  });
  useLayoutEffect(() => {
    if (!active) return;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const onKey = (e: KeyboardEvent) => {
      const step = goKey(pending.current, e, isTyping(e.target));
      pending.current = step.pending;
      clearTimeout(timer);
      if (step.pending) timer = setTimeout(() => (pending.current = false), GO_TIMEOUT_MS);
      // The screen must not act on it too: `L` alone opens the labels.
      if (step.consumed) {
        e.preventDefault();
        e.stopPropagation();
      }
      if (step.jump !== null) latest.current(step.jump);
    };
    // Capture: the sequence is read before a screen's own keys.
    window.addEventListener("keydown", onKey, true);
    return () => {
      window.removeEventListener("keydown", onKey, true);
      clearTimeout(timer);
      pending.current = false;
    };
  }, [active]);
}
