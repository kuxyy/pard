import { Appearance } from "./screens/Appearance.tsx";
import { applyAppearance, DEFAULT_APPEARANCE, type AppearanceView } from "./themes/appearance.ts";
import { CommandPalette } from "./screens/CommandPalette.tsx";
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { commands, events, type AppInfo, type PriorityIconsView, type SourcesView } from "./ipc/bindings.ts";
import { problemText, useEvent } from "./ipc/use-event.ts";
import { SignIn } from "./screens/SignIn.tsx";
import { EmptyState } from "./screens/EmptyState.tsx";
import { Sources } from "./screens/Sources.tsx";
import { Main, type SyncFeed } from "./screens/Main.tsx";
import { AppShell, type Notice } from "./screens/AppShell.tsx";
import { activePage } from "./screens/app-shell.ts";
import { openScope, projectName, scopeFor, scopeKey, type Scope } from "./screens/scope.ts";
import type { TabId } from "./screens/project-tabs.ts";
import { unreadCount } from "./screens/inbox.ts";
import { Inbox } from "./screens/Inbox.tsx";
import type { ReleaseFocus } from "./screens/releases.ts";
import { Actions } from "./screens/Actions.tsx";
import type { RunFocus } from "./screens/actions.ts";
import { isEmpty } from "./screens/sources-list.ts";
import { projectHint, withCreatedProject, type CreatedProject } from "./screens/new-project.ts";
import { ProjectHint } from "./screens/ProjectHint.tsx";
import { chosenProjects, unlinkedRepos } from "./screens/repo-projects.ts";
import { useStore } from "./store/use-store.ts";
import { followKey, issueById, issueByKey, issueKey } from "./store/store.ts";
import { PullRequests } from "./screens/PullRequests.tsx";
import { GO_TIMEOUT_MS, goKey, isTyping, type Jump } from "./shortcuts/go.ts";
import { pressed } from "./shortcuts/registry.ts";
import { syncNow } from "./screens/SyncNowButton.tsx";

type Screen =
  | { name: "starting" }
  | { name: "signed-out"; problem: string | null }
  | { name: "sources"; current: SourcesView }
  | { name: "main"; current: SourcesView }
  | { name: "actions"; current: SourcesView };

const EMPTY_FEED: SyncFeed = { last: null, changedIds: 0, initial: [] };
const NO_PROJECTS: SourcesView["projects"] = [];

export function App() {
  const [appearance, setAppearance] = useState(DEFAULT_APPEARANCE);
  const [editing, setEditing] = useState(false);
  const [fonts, setFonts] = useState<string[]>([]);
  const [problem, setProblem] = useState<string | null>(null);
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
  // Every failed read since sign-in: a Project whose read failed is not waited for.
  const [failedReads, setFailedReads] = useState<ReadonlySet<string>>(new Set());
  useEvent(events.syncStatus, (last) => {
    setFeed((f) => ({ ...f, last }));
    if (last.failures.length > 0) setFailedReads((all) => new Set([...all, ...last.failures]));
  });
  useEvent(events.initialReadProgress, (p) => setFeed((f) => ({ ...f, initial: p.reads })));
  useEvent(events.changed, (c) => setFeed((f) => ({ ...f, changedIds: f.changedIds + c.ids.length })));

  // New issues GitHub confirmed: their temporary id, and GitHub's `node_id`.
  const [renamed, setRenamed] = useState<ReadonlyMap<string, string>>(new Map());
  useEvent(events.issueCreated, (c) => setRenamed((m) => new Map(m).set(c.temporary_id, c.node_id)));
  const follow = useCallback((key: string) => followKey(store.store, key, renamed), [store.store, renamed]);

  // The Projects just created in pard, for the hint in the sidebar, one at a time until
  // dismissed. GitHub's id replaces the temporary one in the chosen sources as soon as known.
  const [createdProjects, setCreatedProjects] = useState<readonly CreatedProject[]>([]);
  // The scope picked in the sidebar or the palette; `null` until then (`openScope`).
  const [pickedScope, setPickedScope] = useState<Scope | null>(null);
  useEvent(events.projectCreated, (c) => {
    setScreen((s) =>
      s.name === "main" || s.name === "sources" || s.name === "actions"
        ? { ...s, current: withCreatedProject(s.current, c.temporary_id, c.node_id) }
        : s,
    );
    setCreatedProjects((all) => all.map((p) => (p.id === c.temporary_id ? { ...p, id: c.node_id, url: c.url } : p)));
    setPickedScope((s) =>
      s?.kind === "project" && s.id === c.temporary_id ? { kind: "project", id: c.node_id } : s,
    );
  });

  // The issue open in the detail, by key; `null` shows the list.
  const [openKey, setOpenKey] = useState<string | null>(null);
  const closeIssue = useCallback(() => setOpenKey(null), []);
  // An open issue a `changed` patch removed from the store: back to the list. A new issue GitHub
  // confirmed stays open under its real key.
  if (openKey !== null && store.loaded) {
    const now = follow(openKey);
    if (now !== openKey) setOpenKey(now ?? null);
  }

  const chosenInOrder = chosen?.projects ?? NO_PROJECTS;
  const scope = useMemo(() => openScope(pickedScope, chosenInOrder), [pickedScope, chosenInOrder]);
  // The tab picked inside a Project: another scope opens on its Issues.
  const [pickedTab, setPickedTab] = useState<{ scope: string; tab: TabId } | null>(null);
  const tab: TabId = pickedTab?.scope === scopeKey(scope) ? pickedTab.tab : "issues";
  // An issue opened from a link, the Inbox or a pull request may be outside the open scope.
  const openIssueInScope = useCallback(
    (key: string) => {
      const issue = issueByKey(store.store, key);
      if (issue !== undefined) {
        const next = scopeFor(store.store, scope, chosenInOrder, issue);
        if (next !== scope) setPickedScope(next);
      }
      setOpenKey(key);
    },
    [store.store, scope, chosenInOrder],
  );

  // The pull requests screen (`G P`) and the PR open in its detail, by key.
  const [prs, setPrs] = useState(false);
  const [openPr, setOpenPr] = useState<string | null>(null);
  // The open PR lands on its checks: an Inbox check alert opened it.
  const [prChecks, setPrChecks] = useState(false);
  // The run an Inbox alert opened on the Actions screen; a new object each time it is opened.
  const [runFocus, setRunFocus] = useState<RunFocus | null>(null);
  const closePr = useCallback(() => setOpenPr(null), []);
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
    setPrs(true);
    setPrChecks(checks);
    setOpenPr(key);
  }, []);
  const openIssueFromPr = useCallback(
    (nodeId: string) => {
      const issue = issueById(store.store, nodeId);
      if (issue === undefined) return;
      setPrs(false);
      openIssueInScope(issueKey(issue));
    },
    [store.store, openIssueInScope],
  );

  // G followed by a letter jumps between screens (src/shortcuts/go.ts).
  const [board, setBoard] = useState(false);
  // The Inbox in place of the issue list (`G N`).
  const [inbox, setInbox] = useState(false);
  const [releasesOpen, setReleasesOpen] = useState(false);
  // The release an Inbox row opened; a new object each time so opening it again selects it again.
  const [releaseFocus, setReleaseFocus] = useState<ReleaseFocus | null>(null);
  const [sourcePalette, setSourcePalette] = useState(false);
  // The issue list's palette, kept here so the sidebar opens it too.
  const [palette, setPalette] = useState(false);
  // A dialog or a menu of the main screen holds the keys.
  const [busy, setBusy] = useState(false);
  const unread = useMemo(() => unreadCount(store.store), [store.store]);
  useLayoutEffect(() => {
    if (screen.name !== "sources" || appearanceOpen) return;
    const shortcut = (event: KeyboardEvent) => {
      if (!pressed(event, "app.commands") || event.defaultPrevented) return;
      event.preventDefault();
      setSourcePalette(true);
    };
    window.addEventListener("keydown", shortcut);
    return () => window.removeEventListener("keydown", shortcut);
  }, [screen.name, appearanceOpen]);
  const jump = (to: Jump) => {
    if (screen.name !== "main" && screen.name !== "sources" && screen.name !== "actions") return;
    setReleaseFocus(null);
    setRunFocus(null);
    setPrChecks(false);
    setPalette(false);
    if (to === "inbox") {
      setInbox(true);
      setPrs(false);
      setOpenPr(null);
      setOpenKey(null);
      if (screen.name !== "main" && !isEmpty(screen.current)) setScreen({ name: "main", current: screen.current });
    } else if (to === "actions") {
      if (!isEmpty(screen.current)) setScreen({ name: "actions", current: screen.current });
    } else if (to !== "sources") {
      setInbox(false);
      setPrs(to === "prs");
      setOpenPr(null);
      if (to !== "prs") {
        // `G I`, `G B` and a sidebar entry land on Issues.
        if (to !== "releases") setPickedTab(null);
        setBoard(to === "board");
        setReleasesOpen(to === "releases");
      }
      setOpenKey(null);
      if (screen.name !== "main" && !isEmpty(screen.current)) setScreen({ name: "main", current: screen.current });
    } else if (screen.name !== "sources") {
      setScreen({ name: "sources", current: screen.current });
    }
  };
  // A Project entry or "All issues": its issues, as a list or as the board when it was on.
  const openScopeIssues = (next: Scope) => {
    setPickedScope(next);
    jump(board ? "board" : "issues");
  };
  useGoKeys(
    !appearanceOpen && (screen.name === "main" || screen.name === "sources" || screen.name === "actions"),
    jump,
  );
  useRefreshKey(screen.name === "main" || screen.name === "sources" || screen.name === "actions");

  const signOut = async () => {
    await commands.signOut().catch(() => {});
    setPalette(false);
    setAttempt((n) => n + 1);
    setFeed(EMPTY_FEED);
    setFailedReads(new Set());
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

  const current = activePage({ screen: screen.name, inbox, prs, releasesOpen });
  // Commands, from the sidebar: the palette of this page, or the issue list's when it has none.
  const openCommands = () => {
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
  };
  let notice: Notice | null = null;
  const createdProject = createdProjects[0];
  // Repositories chosen before every repository had a Project (ADR-0011 decision 2).
  const unlinked =
    screen.name === "sources"
      ? []
      : unlinkedRepos(
          screen.current.repos,
          chosenProjects(screen.current.projects, store.store.projects, { failures: failedReads }),
        );
  if (createdProject !== undefined) {
    const hint = projectHint(createdProject, store.store.projects.get(createdProject.id));
    const settled = hint.kind === "created" || hint.kind === "refused";
    const dismiss = () => setCreatedProjects((all) => all.filter((p) => p !== createdProject));
    notice = {
      key: `${createdProject.id}:${hint.kind}`,
      content: (
        <ProjectHint
          hint={hint}
          onDismiss={dismiss}
          onOpenSources={() => {
            dismiss();
            jump("sources");
          }}
        />
      ),
      // While GitHub still creates it, closing only hides this state: its outcome shows.
      onClose: settled ? dismiss : undefined,
    };
  } else if (unlinked.length > 0) {
    notice = {
      key: `needs-project:${unlinked.join(",")}`,
      content: (
        <div className="project-hint" role="status" aria-label="Repositories without a Project">
          <span>Some repositories need a Project.</span>
          <button type="button" className="button tertiary" onClick={() => jump("sources")}>
            Open Sources
          </button>
        </div>
      ),
    };
  }
  const shell = (page: ReactNode) => (
    <AppShell
      current={current}
      scope={scope}
      onOpenScope={openScopeIssues}
      appearanceOpen={appearanceOpen}
      unread={unread}
      busy={screen.name === "main" && busy}
      sources={screen.current}
      store={store}
      feed={feed}
      notice={notice}
      onJump={jump}
      onCommands={openCommands}
      onAppearance={openAppearance}
      onSignOut={signOut}
    >
      {page}
    </AppShell>
  );

  switch (screen.name) {
    case "sources": {
      const sources = (
        <>
          <Sources
            initial={screen.current}
            store={store.store}
            onSaved={(current, created) => {
              setCreatedProjects((all) => [...all, ...created]);
              setScreen({ name: "main", current });
            }}
            onBack={isEmpty(screen.current) ? null : () => setScreen({ name: "main", current: screen.current })}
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
              projects: isEmpty(screen.current)
                ? undefined
                : screen.current.projects.map((p) => ({ id: p.id, title: projectName(store.store, p) })),
            }}
            actions={{
              onGoToIssues: isEmpty(screen.current) ? undefined : () => jump("issues"),
              onGoToBoard: isEmpty(screen.current) ? undefined : () => jump("board"),
              onGoToReleases: isEmpty(screen.current) ? undefined : () => jump("releases"),
              onOpenScope: isEmpty(screen.current) ? undefined : openScopeIssues,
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
          onBack={() => setScreen({ name: "main", current: screen.current })}
        />,
      );
    case "main":
      if (inbox) {
        return shell(
          <Inbox
            store={store}
            keysOff={appearanceOpen}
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
              setBoard(false);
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
                  setPrChecks(false);
                  setOpenPr(key);
                }}
                onClose={closePr}
                onOpenIssue={openIssueFromPr}
                keysOff={appearanceOpen}
              />
            </div>
          </div>,
        );
      }
      return shell(
        <Main
          onOpenPr={openPrFromIssue}
          themeName={themeName}
          appearanceOpen={appearanceOpen}
          onAppearance={openAppearance}
          board={board}
          onBoardChange={setBoard}
          releasesOpen={releasesOpen}
          releaseFocus={releaseFocus}
          palette={palette}
          onPaletteChange={setPalette}
          onBusyChange={setBusy}
          sources={screen.current}
          feed={feed}
          store={store}
          onOpenSources={() => jump("sources")}
          onSignOut={signOut}
          scope={scope}
          onOpenScope={openScopeIssues}
          tab={tab}
          onOpenTab={(next) => setPickedTab({ scope: scopeKey(scope), tab: next })}
          viewer={viewer}
          openIssue={openKey}
          onOpenIssue={openIssueInScope}
          onCloseIssue={closeIssue}
          priorityIcons={priorityIcons}
          onPriorityIcons={changePriorityIcons}
          follow={follow}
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
