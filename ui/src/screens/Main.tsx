import { useEffect } from "react";
import type { SourcesView, SyncStatus } from "../ipc/bindings.ts";

/** What the sync reported since the app started: the last `syncStatus` and the ids `changed` named. */
export interface SyncFeed {
  last: SyncStatus | null;
  changedIds: number;
}

interface Props {
  sources: SourcesView;
  feed: SyncFeed;
  onOpenSources: () => void;
  onSignOut: () => void;
}

/** Placeholder until the list arrives: what is synced and how the sync is doing. */
export function Main({ sources, feed, onOpenSources, onSignOut }: Props) {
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

  const { last, changedIds } = feed;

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

      <section className="status" aria-label="Sync status">
        <p>
          Syncing {plural(sources.repos.length, "repository", "repositories")} and{" "}
          {plural(sources.projects.length, "Project", "Projects")}.
        </p>
        <p className="secondary mono">
          {last
            ? `Last read: ${plural(last.rest_requests, "REST request", "REST requests")}, ${plural(last.graphql_points, "GraphQL point", "GraphQL points")}.`
            : "Waiting for the first read."}
        </p>
        <p className="secondary mono">{plural(changedIds, "id changed", "ids changed")} since start.</p>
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

function plural(n: number, one: string, many: string): string {
  return `${n} ${n === 1 ? one : many}`;
}
