import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { commands, type InitialReadView, type PriorityIconsView, type SourcesView, type SyncStatus } from "../ipc/bindings.ts";
import { problemText } from "../ipc/use-event.ts";
import type { StoreHandle } from "../store/use-store.ts";
import { IssueList } from "./IssueList.tsx";
import { FieldMenu, FieldNote, type Anchor } from "./FieldMenu.tsx";
import { editPlan, withChange, type EditPlan, type EditTarget, type FieldChoice, type FieldRole } from "./field-edit.ts";
import { IssueDetail } from "./IssueDetail.tsx";
import { EmptyState } from "./EmptyState.tsx";
import { issueDetail } from "./issue-detail.ts";
import { initialReadPercent, initialReadRunning, initialReadText } from "./initial-read.ts";
import { issueById, issueByKey, issueKey } from "../store/store.ts";
import { cannotWrite, textChange, toggled, withState, withText } from "./issue-edit.ts";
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
  sources: SourcesView;
  feed: SyncFeed;
  store: StoreHandle;
  onOpenSources: () => void;
  onSignOut: () => void;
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
  /** A line at the top of the sync status: the Project just created in pard. */
  notice?: ReactNode;
}

/** The start screen: the issue list, with what is synced and how the sync is doing below it. */
export function Main({
  sources,
  feed,
  store,
  onOpenSources,
  onSignOut,
  openIssue,
  onOpenIssue,
  onCloseIssue,
  priorityIcons,
  onPriorityIcons,
  follow,
  notice,
}: Props) {
  // Ctrl+, (Cmd+, on macOS) opens the sources, as Settings does in most desktop apps; single
  // letters are kept for the PRD's keys.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "," && (e.ctrlKey || e.metaKey)) {
        e.preventDefault();
        onOpenSources();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onOpenSources]);

  const { last, changedIds, initial } = feed;
  const reading = initialReadRunning(initial);
  // With no issue yet, the first read is shown in the middle of the list, not under it.
  const readingInList = reading && store.store.issues.size === 0;
  const projectOrder = useMemo(() => sources.projects.map((p) => p.id), [sources.projects]);
  const detail = useMemo(
    () => (openIssue === null ? null : issueDetail(store.store, openIssue, sources.projects)),
    [store.store, openIssue, sources.projects],
  );

  // S and P (and a click on the detail's status or priority): the menu, or a note saying why not.
  const [editing, setEditing] = useState<Editing | null>(null);
  // Where the focus goes back when the menu closes: the list, or the detail's field.
  const returnTo = useRef<HTMLElement | null>(null);
  const { store: current, edit: editStore, refresh } = store;
  const commentWrites = useCommentWrites(store);
  const editField = useCallback(
    (key: string, role: FieldRole, anchor: Element | null) => {
      returnTo.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
      setEditing({ plan: editPlan(current, key, role, projectOrder), anchor: anchorOf(anchor) });
    },
    [current, projectOrder],
  );
  const closeEditing = useCallback(() => {
    setEditing(null);
    returnTo.current?.focus();
  }, []);
  const dismissNote = useCallback(() => setEditing(null), []);
  const pick = (target: EditTarget, choice: FieldChoice, anchor: Anchor) => {
    closeEditing();
    if (choice === target.current) return;
    // Shown at once; the engine queues it and answers with `changed` (ADR-0005).
    const engineHasIt = editStore((s) => withChange(s, target, choice));
    commands.setIssueField(target.issueId, target.projectId, target.role, choice.id).then(
      (queued) => {
        engineHasIt();
        // The engine already showed that value (the menu was opened on an older one): no
        // `changed` follows, so the item is fetched again to drop the pending mark.
        if (!queued) refresh("ProjectItems", [target.itemId]);
      },
      (e: unknown) => {
        engineHasIt();
        refresh("ProjectItems", [target.itemId]);
        setEditing((now) => now ?? { plan: { kind: "note", text: problemText(e) }, anchor });
      },
    );
  };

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

  // Shift+C in the detail, or its button: closes an open issue, reopens a closed one.
  const toggleState = useCallback(
    (key: string) => {
      const issue = issueByKey(current, key);
      if (issue === undefined) return;
      const why = cannotWrite(issue);
      if (why !== null) {
        setEditing({ plan: { kind: "note", text: why }, anchor: anchorOf(null) });
        return;
      }
      const state = toggled(issue.state);
      const engineHasIt = editStore((s) => withState(s, issue.node_id, state));
      commands.setIssueState(issue.node_id, state).then(
        (queued) => {
          engineHasIt();
          if (!queued) refresh("Issues", [issue.node_id]);
        },
        (e: unknown) => {
          engineHasIt();
          refresh("Issues", [issue.node_id]);
          setEditing({ plan: { kind: "note", text: problemText(e) }, anchor: anchorOf(null) });
        },
      );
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
  const repos = useMemo(() => repoChoices(sources.repos, projects), [sources.repos, projects]);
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
    commands.createIssue(id, draft.repo, title, draft.body, projectArgument(draft), replaces).then(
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

  return (
    <main className="screen main">
      <header className="bar">
        <h1 className="title2">pard</h1>
        <span className="spacer" />
        <button type="button" className="button secondary" onClick={onOpenSources}>
          Sources <kbd className="key">Ctrl</kbd>
          <kbd className="key">,</kbd>
        </button>
        <button type="button" className="button tertiary" onClick={onSignOut}>
          Sign out
        </button>
      </header>

      <div className="workspace">
        <IssueList
          store={store.store}
          projectOrder={projectOrder}
          onOpen={onOpenIssue}
          onEditField={editField}
          open={detail === null ? null : openIssue}
          onClose={onCloseIssue}
          onEditIssue={editIssue}
          onCreate={startCreate}
          onToggleState={toggleState}
          onReopen={reopen}
          onDiscard={askDiscard}
          keysOff={creating !== null || discarding !== null || editingText}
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
              <EmptyState title="No issues" text="The chosen repositories and Projects have no issues yet.">
                <button type="button" className="button secondary" onClick={onOpenSources}>
                  Choose sources <kbd className="key">Ctrl</kbd>
                  <kbd className="key">,</kbd>
                </button>
              </EmptyState>
            )
          }
        />
        {detail !== null && openIssue !== null && (
          <IssueDetail
            detail={detail}
            onOpen={onOpenIssue}
            onBack={onCloseIssue}
            onEdit={(role, anchor) => editField(openIssue, role, anchor)}
            priorityIcons={priorityIcons}
            commentWrites={commentWrites}
            editing={editingText}
            onSaveText={saveText}
            onCancelEdit={() => setTextEditing(null)}
            onToggleState={() => toggleState(openIssue)}
          />
        )}
        {creating !== null && (
          <NewIssue
            repos={repos}
            projects={projects}
            lastRepo={lastRepo}
            start={creating.start}
            onCreate={create}
            onCancel={cancelCreate}
          />
        )}
        {discarding !== null && (
          <ConfirmDiscard onDiscard={() => discard(discarding.key, discarding.next)} onCancel={keepIt} />
        )}
      </div>
      {editing?.plan.kind === "menu" && (
        <FieldMenu
          key={`${editing.plan.target.key} ${editing.plan.target.role}`}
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

      <section className="status" aria-label="Sync status">
        {notice}
        <p>
          Syncing {plural(sources.repos.length, "repository", "repositories")} and{" "}
          {plural(sources.projects.length, "Project", "Projects")}.
        </p>
        <p>
          {/* eslint-disable-next-line pard/empty-state -- a part of the sync status line, under the list */}
          {store.loaded ? `${plural(store.store.issues.size, "issue", "issues")} loaded.` : "Loading issues…"}
        </p>
        {store.problem !== null && (
          <p className="problem" role="alert">
            {store.problem}
          </p>
        )}
        {reading ? (
          !readingInList && <InitialRead reads={initial} />
        ) : (
          <>
            <p>
              {last
                ? `Last read: ${plural(last.rest_requests, "REST request", "REST requests")}, ${plural(last.graphql_points, "GraphQL point", "GraphQL points")}.`
                : // eslint-disable-next-line pard/empty-state -- a part of the sync status line, under the list
                  "Waiting for the first read."}
            </p>
            <p>{plural(changedIds, "id changed", "ids changed")} since start.</p>
          </>
        )}
        {last && last.failures.length > 0 && (
          <ul className="failures" aria-label="Failed reads">
            {last.failures.map((f) => (
              <li key={f} className="problem">
                {f}
              </li>
            ))}
          </ul>
        )}
      </section>
    </main>
  );
}

/** An open status or priority menu, or the note shown instead, and where it opens. */
interface Editing {
  plan: EditPlan;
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

/** The first full read of each source, one row per scope, while it runs. */
function InitialRead({ reads }: { reads: InitialReadView[] }) {
  return (
    <ul className="initial-read" aria-label="Initial read">
      {reads.map((r) => {
        const percent = initialReadPercent(r);
        return (
          <li key={r.what} className="initial-read-row">
            <span className="initial-read-what">{r.what}</span>
            <span className="secondary mono">{initialReadText(r)}</span>
            <span
              className="meter"
              role="progressbar"
              aria-label={r.what}
              aria-valuemin={0}
              aria-valuemax={100}
              aria-valuenow={percent ?? undefined}
            >
              <span
                className={percent === null ? "meter-fill unknown" : "meter-fill"}
                style={{ width: `${percent ?? 100}%` }}
              />
            </span>
          </li>
        );
      })}
    </ul>
  );
}

function plural(n: number, one: string, many: string): string {
  return `${n} ${n === 1 ? one : many}`;
}
