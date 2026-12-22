import { NO_FILTERS, type Filters } from "./issue-list.ts";
import { filtersFromView, layoutOf, viewFiltersFromList, viewOfLayout, type SavedView, type ViewFilters, type ViewLayout } from "./saved-views.ts";
import { MembershipMenu, type MembershipTarget } from "./MembershipMenu.tsx";
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { commands, type InitialReadView, type PriorityIconsView, type SourcesView, type SyncStatus } from "../ipc/bindings.ts";
import { problemText } from "../ipc/use-event.ts";
import type { StoreHandle } from "../store/use-store.ts";
import { IssueList } from "./IssueList.tsx";
import { Releases } from "./Releases.tsx";
import type { ReleaseFocus } from "./releases.ts";
import { anchorOf, FieldMenu, FieldNote } from "./FieldMenu.tsx";
import { usePlanningEdit } from "./use-planning-edit.ts";
import type { EditAt } from "../editor/EditableText.tsx";
import { IssueDetail } from "./IssueDetail.tsx";
import type { ViewId } from "./ViewSwitcher.tsx";
import { EmptyState } from "./EmptyState.tsx";
import { issueDetail } from "./issue-detail.ts";
import { emptyScopeText, scopeKey, scopeRepos, type Scope } from "./scope.ts";
import type { PardProject } from "./project-sources.ts";
import { initialReadRunning } from "./initial-read.ts";
import { InitialRead } from "./InitialRead.tsx";
import { plural } from "./sync-info.ts";
import { issueById, issueByKey, issueKey, pullRequestsOfIssue } from "../store/store.ts";
import { priorityHints } from "./planning.ts";
import { bulkStatePlan, cannotWrite, deletableIssues, deleteQuestion, textChange, withBulkState, withoutIssues, withText } from "./issue-edit.ts";
import { ConfirmDeleteIssues } from "./ConfirmDeleteIssues.tsx";
import { ConfirmDiscard, NewIssue } from "./NewIssue.tsx";
import { leaveGuards } from "./leave-guard.ts";
import {
  isRefusedNew,
  newIssueRepos,
  refusedStart,
  temporaryId,
  withNewIssue,
  withoutNewIssue,
  type NewIssueDraft,
  type NewIssueStart,
} from "./new-issue.ts";
import { useCommentWrites } from "./use-comment-writes.ts";
import { Tooltip } from "./Tooltip.tsx";
import { chips, pressed } from "../shortcuts/registry.ts";

/** What the palette can do with pard projects; the app shows the dialogs. */
export interface ProjectCommands {
  onNewProject: () => void;
  onEditProject: (id: string) => void;
  onDeleteProject: (id: string) => void;
  onSyncProjects: () => void;
  /** Copies planning from a GitHub Project, once (ADR-0012). */
  onCopyPlanning?: () => void;
}

/**
 * What the sync reported since the app started: the last `syncStatus`, the ids `changed` named
 * and the last `initialReadProgress` (empty when no source needed a first full read).
 */
export interface SyncFeed {
  last: SyncStatus | null;
  changedIds: number;
  initial: InitialReadView[];
}

/**
 * The workspace width from which Split shows both panes. The Pull requests page splits at 760 px;
 * an issue holds a side column of fields too, so it needs more.
 */
const SPLIT_MIN_WIDTH = 960;

interface Props {
  onAppearance: () => void;
  themeName: string;
  /** How the issues are shown (`ViewSwitcher`). */
  view: ViewId;
  onViewChange: (view: ViewId) => void;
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
  /** The signed-in account's login: which owner's settings page turns Priority on. */
  viewer: string | null;
  onOpenSources: () => void;
  onGoToReleases: () => void;
  onSignOut: () => void;
  /** What the list, the board and the detail show: every issue, one pard project's, or the unfiled (ADR-0013). */
  scope: Scope;
  onOpenScope: (scope: Scope) => void;
  /** The pard projects, in the user's order. */
  projects: readonly PardProject[];
  /** Some open issue is in no project. */
  unfiled: boolean;
  /** A dialog of the app (the project editor) holds the keys. */
  keysOff: boolean;
  /** The palette's project commands: make, edit and delete a pard project. */
  projectCommands: ProjectCommands;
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
  onOpenPr?: (key: string, checks?: boolean) => void;
  /** Currently open saved view (filters and layout seed), when viewing issues via a view. */
  activeView?: SavedView | null;
  /** Incrementing token to re-seed filters from `activeView` or open the new-issue modal from outside. */
  viewNonce?: number;
  createNonce?: number;
  savedViews?: readonly SavedView[];
  onGoToViews?: () => void;
  onOpenView?: (id: string) => void;
  onNewView?: () => void;
  onSaveCurrentView?: (layout: ViewLayout, filters: ViewFilters) => void;
  onUpdateActiveView?: (view: SavedView, layout: ViewLayout, filters: ViewFilters) => void;
}

/** The start screen: the issue list, or the releases, inside the app shell. */
export function Main({
  onAppearance, themeName,
  view: layout, onViewChange,
  releasesOpen = false, releaseFocus = null,
  palette, onPaletteChange, onBusyChange,
  sources,
  feed,
  store,
  viewer,
  onOpenSources,
  onGoToReleases,
  onSignOut,
  scope,
  onOpenScope,
  projects: pardProjects,
  unfiled,
  keysOff: dialogsAbove,
  projectCommands,
  openIssue,
  onOpenIssue,
  onCloseIssue,
  priorityIcons,
  onPriorityIcons,
  follow,
  onOpenPr,
  activeView = null,
  viewNonce = 0,
  createNonce = 0,
  savedViews,
  onGoToViews,
  onOpenView,
  onNewView,
  onSaveCurrentView,
  onUpdateActiveView,
}: Props) {
  const { last, initial } = feed;
  const reading = initialReadRunning(initial);
  // With no issue yet, the first read is shown in the middle of the list, not under it.
  const readingInList = reading && store.store.issues.size === 0;
  const [filters, setFilters] = useState<Filters>(() => (activeView !== null ? filtersFromView(activeView) : NO_FILTERS));
  // Another scope or saved view starts with that view's filters (or none).
  const inScope = scopeKey(scope);
  const viewKey = `${inScope}|${activeView?.id ?? ""}|${viewNonce}`;
  const [filtered, setFiltered] = useState(viewKey);
  if (filtered !== viewKey) {
    setFiltered(viewKey);
    setFilters(activeView !== null ? filtersFromView(activeView) : NO_FILTERS);
  }
  const view = store.store;
  const detail = useMemo(() => (openIssue === null ? null : issueDetail(view, openIssue)), [view, openIssue]);

  // Split (docs/design.md › Split): the list beside the issue, when the workspace is wide enough
  // for both. Narrower, it is the list, and an issue opened covers it, as in the Pull requests page.
  const workspace = useRef<HTMLDivElement>(null);
  const [wide, setWide] = useState(false);
  useLayoutEffect(() => {
    const el = workspace.current;
    if (el === null) return;
    const measure = () => setWide(el.clientWidth >= SPLIT_MIN_WIDTH);
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => observer.disconnect();
  }, []);
  const split = layout === "split" && wide && !releasesOpen;
  // The issue the list has the keys on; the pane beside it shows it until one is opened.
  const [focusedIssue, setFocusedIssue] = useState<string | null>(null);
  const paneKey = split ? (openIssue ?? focusedIssue) : openIssue;
  const pane = useMemo(
    () => (paneKey === null ? null : paneKey === openIssue ? detail : issueDetail(view, paneKey)),
    [view, paneKey, openIssue, detail],
  );

  // S, P, M and Shift+E (and a click on the detail's fields): the menu, or a note saying why not.
  // Where the focus goes back when the menu closes: the list, or the detail's field.
  const returnTo = useRef<HTMLElement | null>(null);
  const { store: current, edit: editStore, refresh } = store;
  const commentWrites = useCommentWrites(store);
  const planning = usePlanningEdit(
    store,
    viewer,
    useCallback(() => {
      returnTo.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    }, []),
  );
  const { editing, setEditing, say: planningSay } = planning;
  const [membership, setMembership] = useState<MembershipTarget | null>(null);
  const editMembership = useCallback((field: MembershipTarget["field"], keys: string[], anchor: Element | null) => {
    const issues = keys.flatMap((key) => issueByKey(current, key) ?? []);
    const why = issues.map(cannotWrite).find((reason) => reason !== null);
    if (why || !issues.length) {
      planningSay(why ?? "Issue no longer available.", anchorOf(anchor));
      return;
    }
    returnTo.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    setMembership({ field, issues, anchor: anchorOf(anchor) });
  }, [current, planningSay]);
  const closeEditing = useCallback(() => {
    setEditing(null);
    setMembership(null);
    returnTo.current?.focus();
  }, [setEditing]);
  const dismissNote = useCallback(() => setEditing(null), [setEditing]);

  // A note where the menu would open: why an edit, a close or a create could not be made.
  const say = useCallback((text: string) => planningSay(text), [planningSay]);

  // E: the open issue's title and description in the editor (docs/prd.md › Keyboard).
  const [textEditing, setTextEditing] = useState<string | null>(null);
  const editingText = textEditing !== null && textEditing === openIssue;
  // Where in the description a click on it put the cursor; `E` leaves it at the title.
  const [editAt, setEditAt] = useState<EditAt | null>(null);
  const editIssue = useCallback(
    (key: string, cursor: EditAt | null = null) => {
      const issue = issueByKey(current, key);
      if (issue === undefined) return;
      const why = cannotWrite(issue);
      if (why !== null) {
        say(why);
        return;
      }
      const edit = () => {
        if (openIssue !== key) onOpenIssue(key);
        setEditAt(cursor);
        setTextEditing(key);
      };
      // Editing another issue leaves this one.
      if (openIssue !== null && openIssue !== key) leaveGuards.leave(edit);
      else edit();
    },
    [current, openIssue, onOpenIssue, say],
  );
  // The title and description from before the last save, for `Ctrl+Z` while that issue stays open.
  const [beforeSave, setBeforeSave] = useState<{ key: string; title: string; body: string } | null>(null);
  if (beforeSave !== null && beforeSave.key !== openIssue) setBeforeSave(null);
  const saveText = (title: string, body: string) => {
    setTextEditing(null);
    const issue = detail?.issue;
    if (issue === undefined || openIssue === null) return;
    if (textChange(issue, title, body) === null) return;
    setBeforeSave({ key: openIssue, title: issue.title, body: issue.body });
    writeText(title, body);
  };
  const undoSave = () => {
    if (beforeSave === null || detail === null) return;
    const why = cannotWrite(detail.issue);
    if (why !== null) {
      say(why);
      return;
    }
    setBeforeSave(null);
    writeText(beforeSave.title, beforeSave.body);
  };
  const writeText = (title: string, body: string) => {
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

  // Shift+C on the list (selected or focused) or in the detail: closes open issues, or reopens
  // when all targeted issues are closed.
  const toggleState = useCallback(
    (keys: string[], anchorEl: Element | null = null) => {
      const anchor = anchorOf(anchorEl);
      const plan = bulkStatePlan(current, keys);
      if (plan.note !== null) {
        planningSay(plan.note, anchor);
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
          setEditing((now) => now ?? { kind: "note", text, anchor });
        } else if (plan.skipped > 0) {
          const verb = plan.state === "Closed" ? "Closed" : "Reopened";
          setEditing(
            (now) =>
              now ?? {
                kind: "note",
                text: `${verb} ${plural(plan.issueIds.length, "issue", "issues")}; ${plan.skipped} skipped.`,
                anchor,
              },
          );
        }
      });
    },
    [current, editStore, refresh, planningSay, setEditing],
  );

  // C: the new-issue form, over the list or the detail. Opened again on a refused new issue, it
  // starts with what that issue was made with, and `next` is where the list's focus goes if
  // the form discards it.
  const [creating, setCreating] = useState<{ start: NewIssueStart | null; next: string | null } | null>(null);
  const startCreate = useCallback(() => setCreating({ start: null, next: null }), []);
  const seenCreateNonce = useRef(createNonce);
  useEffect(() => {
    if (createNonce > seenCreateNonce.current) {
      seenCreateNonce.current = createNonce;
      setCreating({ start: null, next: null });
    }
  }, [createNonce]);
  const [lastRepo, setLastRepo] = useState<string | null>(null);
  useEffect(() => {
    commands.lastIssueRepo().then(setLastRepo, () => {});
  }, []);
  // C inside a pard project takes its repositories, and its labels ride on the new issue (ADR-0013).
  const scopeProject = scope.kind === "project" ? (pardProjects.find((p) => p.id === scope.id) ?? null) : null;
  const inScopeRepos = useMemo(
    () => (scope.kind === "project" ? scopeRepos(scope, pardProjects, sources.repos) : []),
    [scope, pardProjects, sources.repos],
  );
  const repos = useMemo(() => newIssueRepos(inScopeRepos, sources.repos), [inScopeRepos, sources.repos]);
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
      .createIssue(id, draft.repo, title, draft.body, draft.planning, draft.labels, replaces).then(
      () => engineHasIt(),
      (e: unknown) => {
        engineHasIt();
        const gone = replaces === null ? [] : [replaces];
        refresh("Issues", [id, ...gone]);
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
    [current, say],
  );

  // Delete on a new issue GitHub refused: asks, then discards it and its text.
  const [releaseDialog, setReleaseDialog] = useState(false);
  const [discarding, setDiscarding] = useState<{ key: string; next: string | null } | null>(null);
  // Delete on an issue GitHub has, or Delete in the menu of one or many: asks, then deletes them
  // on GitHub for good. They leave the list at once; the focus goes to `next`.
  const [deleting, setDeleting] = useState<{ keys: string[]; next: string | null } | null>(null);
  const askDelete = useCallback(
    (keys: readonly string[], next: string | null) => {
      const issues = deletableIssues(current, keys);
      if (issues.length > 0) setDeleting({ keys: issues.map(issueKey), next });
    },
    [current],
  );
  const askDiscard = useCallback(
    (key: string, next: string | null) => {
      const issue = issueByKey(current, key);
      if (issue === undefined) return;
      if (isRefusedNew(issue)) setDiscarding({ key, next });
      else askDelete([key], next);
    },
    [current, askDelete],
  );
  const deleteIssues = (keys: readonly string[], next: string | null) => {
    setDeleting(null);
    const ids = deletableIssues(current, keys).map((i) => i.node_id);
    if (ids.length === 0) return;
    const engineHasIt = editStore((s) => withoutIssues(s, ids));
    // The open issue leaving the store takes the page back to the list, without asking.
    if (openIssue !== null && keys.includes(openIssue)) setTextEditing(null);
    setCreated(next);
    void Promise.allSettled(ids.map((id) => commands.deleteIssue(id))).then((results) => {
      engineHasIt();
      const failed = results.flatMap((result, idx) => (result.status === "rejected" ? [{ id: ids[idx] ?? "", reason: result.reason }] : []));
      const first = failed[0];
      if (first === undefined) return;
      refresh("Issues", failed.map((f) => f.id));
      say(ids.length === 1 ? problemText(first.reason) : `Could not delete ${failed.length} of ${ids.length} issues: ${problemText(first.reason)}`);
    });
  };
  const keepIt = () => setDiscarding(null);
  const discard = (key: string, next: string | null) => {
    setDiscarding(null);
    const issue = issueByKey(current, key);
    if (issue === undefined) return;
    const id = issue.node_id;
    const engineHasIt = editStore((s) => withoutNewIssue(s, id));
    setCreated(next);
    commands.discardIssue(id).then(
      () => engineHasIt(),
      (e: unknown) => {
        engineHasIt();
        refresh("Issues", [id]);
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

  const dialogOpen = creating !== null || discarding !== null || deleting !== null || releaseDialog || membership !== null || planning.plan?.kind === "menu";
  const busy = dialogOpen || dialogsAbove;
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
      <div ref={workspace} className={`workspace${split ? " split" : ""}`}>
        {releasesOpen ? (
          <Releases repos={sources.repos} store={store.store} focus={releaseFocus} keysOff={busy} onDialog={setReleaseDialog} />
        ) : (
        <IssueList
          key={inScope}
          scope={scope}
          pardProjects={pardProjects}
          unfiled={unfiled}
          repos={sources.repos}
          projectCommands={projectCommands}
          onOpenScope={onOpenScope}
          onAppearance={onAppearance}
          themeName={themeName}
          view={layout}
          onViewChange={onViewChange}
          split={split}
          onFocusIssue={setFocusedIssue}
          onMoveStatus={planning.move}
          store={view}
          filters={filters}
          setFilters={setFilters}
          onOpen={onOpenIssue}
          onOpenPr={onOpenPr}
          onEditField={planning.open}
          onSetField={(target, choice, element) => planning.choose(target, choice, anchorOf(element))}
          onOpenHint={planning.openHint}
          viewer={viewer}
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
          onGoToReleases={onGoToReleases}
          onSignOut={onSignOut}
          onReopen={reopen}
          onDiscard={askDiscard}
          onDelete={askDelete}
          keysOff={busy}
          reveal={reveal}
          priorityIcons={priorityIcons}
          onPriorityIcons={onPriorityIcons}
          activeView={activeView}
          savedViews={savedViews}
          onGoToViews={onGoToViews}
          onOpenView={onOpenView}
          onNewView={onNewView}
          onSaveView={
            onSaveCurrentView
              ? () => onSaveCurrentView(layoutOf(layout), viewFiltersFromList(filters))
              : undefined
          }
          onUpdateView={
            activeView !== null && onUpdateActiveView
              ? () => onUpdateActiveView(activeView, layoutOf(layout), viewFiltersFromList(filters))
              : undefined
          }
          onResetView={
            activeView !== null
              ? () => {
                  setFilters(filtersFromView(activeView));
                  onViewChange(viewOfLayout(activeView.layout));
                }
              : undefined
          }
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
                text={emptyScopeText(scope)}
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
        {split && pane === null && (
          <div className="split-empty">
            <EmptyState title="No issue selected" text="Move to an issue and it shows here." />
          </div>
        )}
        {!releasesOpen && pane !== null && paneKey !== null && (
          <IssueDetail
            detail={pane}
            embedded={split && openIssue === null}
            onOpen={onOpenIssue}
            onBack={onCloseIssue}
            onMembership={(field, anchor) => editMembership(field, [paneKey], anchor)}
            onEdit={(field, anchor) => planning.open([paneKey], field, anchor, [pane.issue.repo])}
            hints={priorityHints(view, [pane.issue.repo], viewer)}
            onHint={planning.openHint}
            priorityIcons={priorityIcons}
            commentWrites={commentWrites}
            editing={editingText}
            onEditText={(cursor) => editIssue(paneKey, cursor)}
            editAt={editAt}
            onSaveText={saveText}
            onCancelEdit={() => setTextEditing(null)}
            onUndoEdit={beforeSave !== null && beforeSave.key === paneKey && !editingText ? undoSave : undefined}
            onToggleState={() => toggleState([paneKey], null)}
            pullRequests={pullRequestsOfIssue(store.store, pane.issue.node_id)}
            onOpenPr={onOpenPr}
          />
        )}
        {creating !== null && (
          <NewIssue
            repos={repos}
            store={view}
            project={scopeProject}
            lastRepo={inScopeRepos.length === 0 || (lastRepo !== null && inScopeRepos.includes(lastRepo)) ? lastRepo : null}
            start={creating.start}
            onCreate={create}
            onCancel={cancelCreate}
          />
        )}
        {discarding !== null && (
          <ConfirmDiscard onDiscard={() => discard(discarding.key, discarding.next)} onCancel={keepIt} />
        )}
        {deleting !== null && (
          <ConfirmDeleteIssues
            question={deleteQuestion(deletableIssues(current, deleting.keys))}
            many={deleting.keys.length > 1}
            onDelete={() => deleteIssues(deleting.keys, deleting.next)}
            onCancel={() => setDeleting(null)}
          />
        )}
      </div>
      {membership && <MembershipMenu target={membership} store={store} onClose={closeEditing} onProblem={say} />}
      {editing?.kind === "menu" && planning.plan?.kind === "menu" && (
        <FieldMenu
          key={planning.plan.target.menuKey}
          target={planning.plan.target}
          anchor={editing.anchor}
          priorityIcons={priorityIcons}
          hints={planning.hints}
          onHint={planning.openHint}
          onPick={(choice) => {
            if (planning.plan?.kind !== "menu") return;
            closeEditing();
            planning.choose(planning.plan.target, choice, editing.anchor);
          }}
          onClose={closeEditing}
        />
      )}
      {editing?.kind === "menu" && planning.plan?.kind === "note" && (
        <FieldNote text={planning.plan.text} anchor={editing.anchor} onClose={dismissNote} />
      )}
      {editing?.kind === "note" && <FieldNote text={editing.text} anchor={editing.anchor} onClose={dismissNote} />}
    </div>
  );
}
