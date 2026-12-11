import { useEffect, useMemo } from "react";
import type { InitialReadView, PriorityIconsView, SourcesView, SyncStatus } from "../ipc/bindings.ts";
import type { StoreState } from "../store/sync.ts";
import { IssueList } from "./IssueList.tsx";
import { IssueDetail } from "./IssueDetail.tsx";
import { EmptyState } from "./EmptyState.tsx";
import { issueDetail } from "./issue-detail.ts";
import { initialReadPercent, initialReadRunning, initialReadText } from "./initial-read.ts";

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
  store: StoreState;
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
          open={detail === null ? null : openIssue}
          onClose={onCloseIssue}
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
        {detail !== null && <IssueDetail detail={detail} onOpen={onOpenIssue} onBack={onCloseIssue} priorityIcons={priorityIcons} />}
      </div>

      <section className="status" aria-label="Sync status">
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
