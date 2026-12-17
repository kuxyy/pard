import { NO_FILTERS, type Filters } from "./issue-list.ts";
import { MembershipMenu, type MembershipTarget } from "./MembershipMenu.tsx";
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { commands, type InitialReadView, type PriorityIconsView, type SourcesView, type SyncStatus } from "../ipc/bindings.ts";
import { problemText } from "../ipc/use-event.ts";
import type { StoreHandle } from "../store/use-store.ts";
import { IssueList } from "./IssueList.tsx";
import { Releases } from "./Releases.tsx";
import type { ReleaseFocus } from "./releases.ts";
import { FieldMenu, FieldNote, type Anchor } from "./FieldMenu.tsx";
import {
  bulkEditPlan,
  resolveBulkChoice,
  withBulkChanges,
  type BulkEditPlan,
  type BulkEditTarget,
  type FieldChoice,
  type FieldRole,
  type ResolvedBulkChange,
} from "./field-edit.ts";
import { IssueDetail } from "./IssueDetail.tsx";
import { EmptyState } from "./EmptyState.tsx";
import { issueDetail } from "./issue-detail.ts";
import { projectName, scopeKey, workflowStore, type Scope } from "./scope.ts";
import { initialReadRunning } from "./initial-read.ts";
import { InitialRead } from "./InitialRead.tsx";
import { plural } from "./sync-info.ts";
import { issueById, issueByKey, issueKey, projectById, pullRequestsOfIssue } from "../store/store.ts";
import { openTab, projectTabs, type TabId } from "./project-tabs.ts";
import { PANEL_ID, ProjectTabs, tabElementId } from "./ProjectTabs.tsx";
import { ProjectOverview } from "./ProjectOverview.tsx";
import { readmeText, withReadme } from "./overview.ts";
import { localDay, viewFilter, viewNote } from "./view-filter.ts";
import { mappedFields } from "./issue-list.ts";
import { bulkStatePlan, cannotWrite, textChange, withBulkState, withText } from "./issue-edit.ts";
import { ConfirmDiscard, NewIssue } from "./NewIssue.tsx";
import {
  chosenProjects,
  isRefusedNew,
  projectArgument,
  refusedStart,
  repoChoices,
  temporaryId,
  temporaryItemId,
  withNewIssue,
  withoutNewIssue,
  type NewIssueDraft,
  type NewIssueStart,
} from "./new-issue.ts";
import { useCommentWrites } from "./use-comment-writes.ts";
import { Tooltip } from "./Tooltip.tsx";
import { chips, pressed } from "../shortcuts/registry.ts";

/** The new-issue form has no planning to pick yet: nothing is sent, and GitHub answers Backlog. */
const NO_PLANNING_PICKS = { status: null, priority: null, effort: null, milestone: null };

/**
 * What the sync reported since the app started: the last `syncStatus`, the ids `changed` named
 * and the last `initialReadProgress` (empty when no source needed a first full read).
 */
export interface SyncFeed {
  last: SyncStatus | null;
  changedIds: number;
  initial: InitialReadView[];
}

interface Props {
  appearanceOpen: boolean;
  onAppearance: () => void;
  themeName: string;
  board: boolean;
  onBoardChange: (board: boolean) => void;
  releasesOpen?: boolean;
  /** The command palette, opened by `Ctrl+K` here or by the sidebar. */
  palette: boolean;
  onPaletteChange: (open: boolean) => void;
  /** A dialog or a menu of this screen holds the keys, or no longer does. */
  onBusyChange: (busy: boolean) => void;
  /** The release an Inbox row opened, selected when Releases shows. */
  releaseFocus?: ReleaseFocus | null;
  sources: SourcesView;
  feed: SyncFeed;
  store: StoreHandle;
  onOpenSources: () => void;
  onSignOut: () => void;
  /** What the list, the board and the detail show: every Project, or one (ADR-0011). */
  scope: Scope;
  onOpenScope: (scope: Scope) => void;
  /** The tab picked inside the open Project: Overview, Issues or one of its views. */
  tab: TabId;
  onOpenTab: (tab: TabId) => void;
  /** The signed-in user's login, for a view's `@me`; `null` while unknown. */
  viewer: string | null;
  /** The issue open in the detail, by key `owner/name#12`, or `null` for the list. */
  openIssue: string | null;
  /** Opens an issue in the detail: from the list, `J`/`K` in the detail or a link. */
  onOpenIssue: (key: string) => void;
  /** Back from the detail to the list. */
  onCloseIssue: () => void;
  priorityIcons: PriorityIconsView;
  onPriorityIcons: (icons: PriorityIconsView) => void;
  /**
   * Where a key points now (`followKey`): a new issue's temporary key becomes its real one once
   * GitHub answers; `undefined` when the issue is gone.
   */
  follow: (key: string) => string | undefined;
  /** Opens a pull request linked to the open issue, by key `owner/name#12`. */
  onOpenPr?: (key: string) => void;
}

/** The start screen: the issue list, or the releases, inside the app shell. */
export function Main({
  appearanceOpen, onAppearance, themeName,
  board, onBoardChange,
  releasesOpen = false, releaseFocus = null,
  palette, onPaletteChange, onBusyChange,
  sources,
  feed,
  store,
  onOpenSources,
  onSignOut,
  scope,
  onOpenScope,
  tab,
  onOpenTab,
  viewer,
  openIssue,
  onOpenIssue,
  onCloseIssue,
  priorityIcons,
  onPriorityIcons,
  follow,
  onOpenPr,
}: Props) {
  const { last, initial } = feed;
  const reading = initialReadRunning(initial);
  // With no issue yet, the first read is shown in the middle of the list, not under it.
  const readingInList = reading && store.store.issues.size === 0;
  const [filters, setFilters] = useState<Filters>(NO_FILTERS);
  // Another scope starts with no filter.
  const inScope = scopeKey(scope);
  const [filtered, setFiltered] = useState(inScope);
  if (filtered !== inScope) {
    setFiltered(inScope);
    setFilters(NO_FILTERS);
  }
  const scopeId = scope.kind === "project" ? scope.id : null;
  // What the list, the board, the detail and the S and P menus read: inside a Project, its
  // workflow alone.
  const view = useMemo(
    () => workflowStore(store.store, scopeId === null ? { kind: "all" } : { kind: "project", id: scopeId }),
    [store.store, scopeId],
  );
  const detailProjects = useMemo(() => {
    if (scopeId !== null) return sources.projects.filter((p) => p.id === scopeId);
    const selected = sources.projects.find((p) => p.id === filters.project);
    return selected ? [selected, ...sources.projects.filter((p) => p !== selected)] : sources.projects;
  }, [filters.project, scopeId, sources.projects]);
  const detailOrder = useMemo(() => detailProjects.map((p) => p.id), [detailProjects]);
  const projectOrder = useMemo(
    () => (scopeId === null ? sources.projects.map((p) => p.id) : [scopeId]),
    [scopeId, sources.projects],
  );
  const detail = useMemo(
    () => (openIssue === null ? null : issueDetail(view, openIssue, detailProjects)),
    [view, openIssue, detailProjects],
  );

  // S and P (and a click on the detail's status or priority): the menu, or a note saying why not.
  const [editing, setEditing] = useState<Editing | null>(null);
  // Where the focus goes back when the menu closes: the list, or the detail's field.
  const returnTo = useRef<HTMLElement | null>(null);
  const { store: current, edit: editStore, refresh } = store;
  const commentWrites = useCommentWrites(store);
  const editField = useCallback(
    (keys: string[], role: FieldRole, anchor: Element | null, order: readonly string[] = detailOrder) => {
      returnTo.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
      setEditing({ plan: bulkEditPlan(view, keys, role, order), anchor: anchorOf(anchor) });
    },
    [view, detailOrder],
  );
  const [membership, setMembership] = useState<MembershipTarget | null>(null);
  const editMembership = useCallback((field: MembershipTarget["field"], keys: string[], anchor: Element | null) => {
    const issues = keys.flatMap((key) => issueByKey(current, key) ?? []);
    const why = issues.map(cannotWrite).find((reason) => reason !== null);
    if (why || !issues.length) {
      setEditing({ plan: { kind: "note", text: why ?? "Issue no longer available." }, anchor: anchorOf(anchor) });
      return;
    }
    returnTo.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    setMembership({ field, issues, anchor: anchorOf(anchor) });
  }, [current]);
  const closeEditing = useCallback(() => {
    setEditing(null);
    setMembership(null);
    returnTo.current?.focus();
  }, []);
  const dismissNote = useCallback(() => setEditing(null), []);
  const pick = (target: BulkEditTarget, choice: FieldChoice, anchor: Anchor) => {
    closeEditing();
    setField(target, choice, anchor);
  };
  // What picking an option writes, from the S or P menu and from a row's context menu.
  const setField = (target: BulkEditTarget, choice: FieldChoice, anchor: Anchor) => {
    const { updates, skipped } = resolveBulkChoice(target, choice);
    submitFields(target.role, updates, skipped, anchor);
  };
  const submitFields = (role: FieldRole, updates: ResolvedBulkChange[], skipped: number, anchor: Anchor) => {
    const what = role === "Status" ? "status" : "priority";
    if (updates.length === 0) {
      if (skipped > 0) {
        setEditing({
          plan: {
            kind: "note",
            text: `Skipped ${plural(skipped, "issue", "issues")} with no matching ${what} option.`,
          },
          anchor,
        });
      }
      return;
    }
    // Single optimistic store update for all targeted issues (ADR-0005).
    const engineHasIt = editStore((s) => withBulkChanges(s, updates));
    void Promise.allSettled(
      updates.map((u) => commands.setIssueField(u.issueId, u.projectId, role, u.optionId)),
    ).then((results) => {
      engineHasIt();
      const refreshIds: string[] = [];
      const errors: string[] = [];
      results.forEach((result, idx) => {
        const u = updates[idx];
        if (u === undefined) return;
        if (result.status === "fulfilled") {
          // Engine already showed that value: no `changed` follows, so refresh to drop pending mark.
          if (!result.value) refreshIds.push(u.itemId);
        } else {
          refreshIds.push(u.itemId);
          errors.push(problemText(result.reason));
        }
      });
      if (refreshIds.length > 0) refresh("ProjectItems", refreshIds);
      if (errors.length > 0) {
        const text =
          updates.length === 1
            ? (errors[0] ?? "Could not update issue.")
            : `Could not update ${errors.length} of ${updates.length} issues: ${errors[0]}`;
        setEditing((now) => now ?? { plan: { kind: "note", text }, anchor });
      } else if (skipped > 0) {
        setEditing(
          (now) =>
            now ?? {
              plan: {
                kind: "note",
                text: `Updated ${plural(updates.length, "issue", "issues")}; ${skipped} skipped (no matching ${what}).`,
              },
              anchor,
            },
        );
      }
    });
  };

  // The open Project's tabs (ADR-0011 decision 9); All issues and Releases have none.
  const project = scopeId === null ? undefined : projectById(current, scopeId);
  const tabbed = scopeId !== null && !releasesOpen;
  const tabs = useMemo(() => projectTabs(project?.views ?? []), [project]);
  const activeTab = tabbed ? openTab(tab, tabs) : "issues";
  const githubView = tabs.find((t) => t.id === activeTab)?.view ?? null;
  const today = useToday();
  const shownView = useMemo(() => {
    if (githubView === null) return null;
    const fields = mappedFields(project);
    const filter = viewFilter(githubView, {
      statusField: fields.status,
      priorityField: fields.priority,
      cycleField: fields.cycle,
      iterations: project?.iterations ?? [],
      viewer,
      today,
    });
    return { matches: filter.matches, note: viewNote(filter) };
  }, [githubView, project, viewer, today]);
  const overview = activeTab === "overview";

  // A note where the menu would open: why an edit, a close or a create could not be made.
  const say = (text: string) => setEditing({ plan: { kind: "note", text }, anchor: anchorOf(null) });

  // E: the open issue's title and description in the editor (docs/prd.md › Keyboard).
  const [textEditing, setTextEditing] = useState<string | null>(null);
  const editingText = textEditing !== null && textEditing === openIssue;
  const editIssue = useCallback(
    (key: string) => {
      const issue = issueByKey(current, key);
      if (issue === undefined) return;
      const why = cannotWrite(issue);
      if (why !== null) {
        setEditing({ plan: { kind: "note", text: why }, anchor: anchorOf(null) });
        return;
      }
      if (openIssue !== key) onOpenIssue(key);
      setTextEditing(key);
    },
    [current, openIssue, onOpenIssue],
  );
  const saveText = (title: string, body: string) => {
    setTextEditing(null);
    const issue = detail?.issue;
    if (issue === undefined) return;
    const change = textChange(issue, title, body);
    if (change === null) return;
    // Shown at once; the engine queues it and answers with `changed` (ADR-0005).
    const engineHasIt = editStore((s) => withText(s, issue.node_id, change));
    commands.editIssue(issue.node_id, change.title, change.body).then(
      (queued) => {
        engineHasIt();
        if (!queued) refresh("Issues", [issue.node_id]);
      },
      (e: unknown) => {
        engineHasIt();
        refresh("Issues", [issue.node_id]);
        say(problemText(e));
      },
    );
  };

  // E on the Overview: the Project's readme in the editor, saved as an issue's text is.
  const [readmeEditing, setReadmeEditing] = useState<string | null>(null);
  const editingReadme = overview && openIssue === null && readmeEditing !== null && readmeEditing === scopeId;
  const editReadme = useCallback(() => setReadmeEditing(scopeId), [scopeId]);
  const saveReadme = (readme: string) => {
    setReadmeEditing(null);
    if (project === undefined || readme === readmeText(project)) return;
    const { id } = project;
    const engineHasIt = editStore((s) => withReadme(s, id, readme));
    commands.setProjectReadme(id, readme).then(
      () => engineHasIt(),
      (e: unknown) => {
        engineHasIt();
        refresh("Projects", [id]);
        say(problemText(e));
      },
    );
  };

  // Shift+C on the list (selected or focused) or in the detail: closes open issues, or reopens
  // when all targeted issues are closed.
  const toggleState = useCallback(
    (keys: string[], anchorEl: Element | null = null) => {
      const anchor = anchorOf(anchorEl);
      const plan = bulkStatePlan(current, keys);
      if (plan.note !== null) {
        setEditing({ plan: { kind: "note", text: plan.note }, anchor });
        return;
      }
      if (plan.issueIds.length === 0) return;
      const engineHasIt = editStore((s) => withBulkState(s, plan.issueIds, plan.state));
      void Promise.allSettled(plan.issueIds.map((id) => commands.setIssueState(id, plan.state))).then((results) => {
        engineHasIt();
        const refreshIds: string[] = [];
        const errors: string[] = [];
        results.forEach((result, idx) => {
          const id = plan.issueIds[idx];
          if (id === undefined) return;
          if (result.status === "fulfilled") {
            if (!result.value) refreshIds.push(id);
          } else {
            refreshIds.push(id);
            errors.push(problemText(result.reason));
          }
        });
        if (refreshIds.length > 0) refresh("Issues", refreshIds);
        if (errors.length > 0) {
          const text =
            plan.issueIds.length === 1
              ? (errors[0] ?? "Could not update issue.")
              : `Could not update ${errors.length} of ${plan.issueIds.length} issues: ${errors[0]}`;
          setEditing((now) => now ?? { plan: { kind: "note", text }, anchor });
        } else if (plan.skipped > 0) {
          const verb = plan.state === "Closed" ? "Closed" : "Reopened";
          setEditing(
            (now) =>
              now ?? {
                plan: {
                  kind: "note",
                  text: `${verb} ${plural(plan.issueIds.length, "issue", "issues")}; ${plan.skipped} skipped.`,
                },
                anchor,
              },
          );
        }
      });
    },
    [current, editStore, refresh],
  );

  // C: the new-issue form, over the list or the detail. Opened again on a refused new issue, it
  // starts with what that issue was made with, and `next` is where the list's focus goes if
  // the form discards it.
  const [creating, setCreating] = useState<{ start: NewIssueStart | null; next: string | null } | null>(null);
  const startCreate = useCallback(() => setCreating({ start: null, next: null }), []);
  const [lastRepo, setLastRepo] = useState<string | null>(null);
  useEffect(() => {
    commands.lastIssueRepo().then(setLastRepo, () => {});
  }, []);
  const projects = useMemo(() => chosenProjects(current, sources.projects), [current, sources.projects]);
  // C inside a Project creates into it: its Project and its repositories come first.
  const formProjects = useMemo(
    () => (scopeId === null ? projects : [...projects].sort((a, b) => Number(b.id === scopeId) - Number(a.id === scopeId))),
    [projects, scopeId],
  );
  const scopeRepos = useMemo(() => projects.find((p) => p.id === scopeId)?.repositories ?? [], [projects, scopeId]);
  const repos = useMemo(
    () => [...new Set([...scopeRepos, ...repoChoices(sources.repos, projects)])],
    [scopeRepos, sources.repos, projects],
  );
  const scopes = useMemo(
    () => sources.projects.map((p) => ({ id: p.id, title: projectName(current, p) })),
    [current, sources.projects],
  );
  // The issue just created, focused in the list: its temporary key, then its real one.
  const [created, setCreated] = useState<string | null>(null);
  const reveal = created === null ? null : (follow(created) ?? null);
  const create = (draft: NewIssueDraft) => {
    // Made again from a refused one: that one leaves in the same step (decision log 2026-12-11).
    const replaces = creating?.start?.replaces ?? null;
    setCreating(null);
    const id = temporaryId();
    const title = draft.title.trim();
    const engineHasIt = editStore((s) =>
      withNewIssue(replaces === null ? s : withoutNewIssue(s, replaces), id, draft),
    );
    setLastRepo(draft.repo);
    const key = issueKey({ repo: draft.repo, number: 0, node_id: id });
    const replacedOpen = replaces !== null && detail?.issue.node_id === replaces;
    if (openIssue === null || replacedOpen) setCreated(key);
    // The refused issue was open in the detail: the detail shows the one made from it.
    if (replacedOpen) onOpenIssue(key);
    commands
      .createIssue(id, draft.repo, title, draft.body, NO_PLANNING_PICKS, [], projectArgument(draft), replaces).then(
      () => engineHasIt(),
      (e: unknown) => {
        engineHasIt();
        const gone = replaces === null ? [] : [replaces];
        refresh("Issues", [id, ...gone]);
        refresh("ProjectItems", [id, ...gone].map(temporaryItemId));
        say(problemText(e));
      },
    );
  };

  // Enter on a new issue GitHub refused: the form again, with what it was made with.
  const reopen = useCallback(
    (key: string, next: string | null) => {
      const issue = issueByKey(current, key);
      if (issue === undefined || !isRefusedNew(issue)) return;
      commands.refusedCreate(issue.node_id).then(
        (made) => {
          if (made !== null) setCreating({ start: refusedStart(issue.node_id, made), next });
        },
        (e: unknown) => say(problemText(e)),
      );
    },
    [current],
  );

  // Delete on a new issue GitHub refused: asks, then discards it and its text.
  const [discarding, setDiscarding] = useState<{ key: string; next: string | null } | null>(null);
  const askDiscard = useCallback(
    (key: string, next: string | null) => {
      const issue = issueByKey(current, key);
      if (issue === undefined || !isRefusedNew(issue)) return;
      returnTo.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
      setDiscarding({ key, next });
    },
    [current],
  );
  const keepIt = () => {
    setDiscarding(null);
    returnTo.current?.focus();
  };
  const discard = (key: string, next: string | null) => {
    setDiscarding(null);
    const issue = issueByKey(current, key);
    if (issue === undefined) return;
    const id = issue.node_id;
    const engineHasIt = editStore((s) => withoutNewIssue(s, id));
    if (openIssue === key) onCloseIssue();
    setCreated(next);
    commands.discardIssue(id).then(
      () => engineHasIt(),
      (e: unknown) => {
        engineHasIt();
        refresh("Issues", [id]);
        refresh("ProjectItems", [temporaryItemId(id)]);
        say(problemText(e));
      },
    );
  };
  // Leaving the form opened on a refused issue discards that issue: the form asked first.
  const cancelCreate = () => {
    const from = creating;
    setCreating(null);
    const replaced = from?.start == null ? undefined : issueById(current, from.start.replaces);
    if (from !== null && replaced !== undefined) discard(issueKey(replaced), from.next);
  };

  const dialogOpen = creating !== null || discarding !== null || editingText || editingReadme || membership !== null || editing?.plan.kind === "menu";
  const busy = appearanceOpen || dialogOpen;
  // The sidebar waits for a dialog or a menu of this screen. Appearance is not one: its modal
  // covers the sidebar by itself.
  useEffect(() => {
    onBusyChange(dialogOpen);
    return () => onBusyChange(false);
  }, [dialogOpen, onBusyChange]);
  useLayoutEffect(() => {
    const shortcut = (event: KeyboardEvent) => {
      if (!pressed(event, "app.commands") || event.defaultPrevented || busy || palette) return;
      event.preventDefault();
      onPaletteChange(true);
    };
    window.addEventListener("keydown", shortcut);
    return () => window.removeEventListener("keydown", shortcut);
  }, [busy, palette, onPaletteChange]);

  return (
    <div className="page">
      {tabbed && detail === null && (
        <ProjectTabs tabs={tabs} open={activeTab} disabled={busy} onOpen={onOpenTab} />
      )}
      <div
        className="workspace"
        {...(tabbed && detail === null
          ? { id: PANEL_ID, role: "tabpanel", "aria-labelledby": tabElementId(activeTab) }
          : {})}
      >
        {releasesOpen ? (
          <Releases repos={sources.repos} store={store.store} focus={releaseFocus} />
        ) : (
        <IssueList
          key={inScope}
          scopes={scopes}
          onOpenScope={onOpenScope}
          onAppearance={onAppearance}
          themeName={themeName}
          view={shownView}
          overview={overview}
          board={githubView === null ? board : githubView.layout === "Board"}
          // A view's layout is GitHub's: going to the list or the board leaves it for Issues.
          onBoardChange={(next) => {
            onOpenTab("issues");
            onBoardChange(next);
          }}
          onMoveStatus={(updates, anchor, skipped) => submitFields("Status", updates, skipped, anchorOf(anchor))}
          store={view}
          filters={filters}
          setFilters={setFilters}
          projectOrder={projectOrder}
          onOpen={onOpenIssue}
          onEditField={editField}
          onSetField={(target, choice, element) => setField(target, choice, anchorOf(element))}
          onEditLabels={(keys, el) => editMembership("labels", keys, el)}
          onEditAssignees={(keys, el) => editMembership("assignees", keys, el)}
          renderMembership={(props) => <MembershipMenu {...props} store={store} onProblem={say} />}
          open={detail === null ? null : openIssue}
          onClose={onCloseIssue}
          onEditIssue={editIssue}
          onCreate={startCreate}
          onToggleState={toggleState}
          palette={palette}
          onOpenPalette={() => onPaletteChange(true)}
          onClosePalette={() => onPaletteChange(false)}
          onOpenSources={onOpenSources}
          onSignOut={onSignOut}
          onReopen={reopen}
          onDiscard={askDiscard}
          keysOff={busy}
          reveal={reveal}
          priorityIcons={priorityIcons}
          onPriorityIcons={onPriorityIcons}
          empty={
            readingInList ? (
              <EmptyState
                title="Reading your issues"
                text="The first read of each source runs once. Issues show up here as soon as it ends."
              >
                <InitialRead reads={initial} />
              </EmptyState>
            ) : last === null ? (
              // No read has ended yet: an empty list does not mean the sources have no issues.
              <EmptyState title="Reading your issues" text="Waiting for the first read of your sources." />
            ) : !store.loaded ? (
              <EmptyState title="Loading issues" text="Reading the local copy of your sources." />
            ) : (
              <EmptyState
                title="No issues"
                text={
                  scopeId === null
                    ? "The chosen repositories and Projects have no issues yet."
                    : "This Project and its repositories have no issues yet."
                }
              >
                <Tooltip label="Choose sources" keys={chips("app.sources")}>
                  {(trigger) => (
                    <button type="button" className="button secondary" onClick={onOpenSources} {...trigger}>
                      Choose sources
                    </button>
                  )}
                </Tooltip>
              </EmptyState>
            )
          }
        />
        )}
        {overview && detail === null && (
          <ProjectOverview
            key={`overview ${inScope}`}
            project={project}
            editing={editingReadme}
            keysOff={busy || palette}
            onEdit={editReadme}
            onSave={saveReadme}
            onCancel={() => setReadmeEditing(null)}
            onProblem={say}
          />
        )}
        {!releasesOpen && detail !== null && openIssue !== null && (
          <IssueDetail
            detail={detail}
            onOpen={onOpenIssue}
            onBack={onCloseIssue}
            onMembership={(field, anchor) => editMembership(field, [openIssue], anchor)}
            onEdit={(role, anchor) => editField([openIssue], role, anchor)}
            priorityIcons={priorityIcons}
            commentWrites={commentWrites}
            editing={editingText}
            onSaveText={saveText}
            onCancelEdit={() => setTextEditing(null)}
            onToggleState={() => toggleState([openIssue], null)}
            pullRequests={pullRequestsOfIssue(store.store, detail.issue.node_id)}
            onOpenPr={onOpenPr}
          />
        )}
        {creating !== null && (
          <NewIssue
            repos={repos}
            projects={formProjects}
            lastRepo={scopeRepos.length === 0 || (lastRepo !== null && scopeRepos.includes(lastRepo)) ? lastRepo : null}
            start={creating.start}
            onCreate={create}
            onCancel={cancelCreate}
          />
        )}
        {discarding !== null && (
          <ConfirmDiscard onDiscard={() => discard(discarding.key, discarding.next)} onCancel={keepIt} />
        )}
      </div>
      {membership && <MembershipMenu target={membership} store={store} onClose={closeEditing} onProblem={say} />}
      {editing?.plan.kind === "menu" && (
        <FieldMenu
          key={editing.plan.target.menuKey}
          target={editing.plan.target}
          anchor={editing.anchor}
          priorityIcons={priorityIcons}
          onPick={(choice) => editing.plan.kind === "menu" && pick(editing.plan.target, choice, editing.anchor)}
          onClose={closeEditing}
        />
      )}
      {editing?.plan.kind === "note" && (
        <FieldNote text={editing.plan.text} anchor={editing.anchor} onClose={dismissNote} />
      )}
    </div>
  );
}

/**
 * Today, kept current across midnight: looked at again when the window gets the focus and once a
 * minute (a sync that finds nothing tells the UI nothing). An unchanged day renders nothing.
 */
function useToday(): string {
  const [today, setToday] = useState(() => localDay());
  useEffect(() => {
    const look = () => setToday(localDay());
    const timer = setInterval(look, 60_000);
    window.addEventListener("focus", look);
    return () => {
      clearInterval(timer);
      window.removeEventListener("focus", look);
    };
  }, []);
  return today;
}

/** An open status or priority menu, or the note shown instead, and where it opens. */
interface Editing {
  plan: BulkEditPlan;
  anchor: Anchor;
}

/** The box a menu opens under: the focused row, the detail's field, or the window's middle. */
function anchorOf(element: Element | null): Anchor {
  if (element !== null) {
    const box = element.getBoundingClientRect();
    return { left: box.left, top: box.top, bottom: box.bottom };
  }
  const middle = window.innerHeight / 3;
  return { left: window.innerWidth / 2 - 105, top: middle, bottom: middle };
}
