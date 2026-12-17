import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { commands } from "../ipc/bindings.ts";
import type { Store } from "../store/store.ts";
import { IssueEditor } from "./IssueEditor.tsx";
import {
  defaultRepo,
  draftOf,
  draftProblem,
  hasTypedText,
  keepPicks,
  knownLabels,
  leavesProject,
  mergeLabels,
  repoOffer,
  startLabels,
  startRepos,
  NO_PICKS,
  type NewIssueDraft,
  type NewIssuePicks,
  type NewIssueStart,
} from "./new-issue.ts";
import type { PardProject } from "./project-sources.ts";
import { same } from "./planning.ts";
import { Tooltip } from "./Tooltip.tsx";
import { Select } from "./Select.tsx";
import { chips, pressed } from "../shortcuts/registry.ts";

interface Props {
  /** Where the issue can go, in order (`newIssueRepos`). */
  repos: readonly string[];
  /** What each repository offers to plan with, and the labels issues already use. */
  store: Store;
  /** The pard project the list is in: the repository comes from it and its labels start picked (ADR-0013). */
  project: PardProject | null;
  /** The repository the last issue went to, if any. */
  lastRepo: string | null;
  /**
   * A new issue GitHub refused, to make again: the form starts with what it was made with and
   * says why GitHub refused it. `null` for a new form.
   */
  start: NewIssueStart | null;
  onCreate: (draft: NewIssueDraft) => void;
  onCancel: () => void;
}

/** The form value of a menu's "none" choice: an option name is never empty. */
const NONE = "";

/** The labels the repository's issues already carry, then the ones read from GitHub. */
function useRepoLabels(store: Store, repo: string): string[] {
  const [read, setRead] = useState<{ repo: string; names: string[] } | null>(null);
  useEffect(() => {
    let active = true;
    if (repo === "") return;
    commands.repoIssueOptions([repo]).then(
      (results) => {
        const found = results.find((r) => same(r.repo, repo));
        if (active && found !== undefined) setRead({ repo, names: found.labels.map((l) => l.name) });
      },
      () => {},
    );
    return () => {
      active = false;
    };
  }, [repo]);
  return useMemo(() => knownLabels(store, repo, read !== null && read.repo === repo ? read.names : []), [store, repo, read]);
}

/**
 * The new-issue form (`C`; Figma `96:4315`): a dialog over the list with the repository, the
 * title, a plain Markdown description and, each only when the repository offers it, Status,
 * Priority, Estimate, Milestone and Labels. Status shows Backlog, GitHub's default, and sends one
 * only if picked. `Ctrl+Enter` creates, `Esc` leaves and asks first when text would be lost.
 * Opened again on a refused issue, leaving always asks: it discards that issue too.
 */
export function NewIssue({ repos: chosen, store, project, lastRepo, start, onCreate, onCancel }: Props) {
  const repos = startRepos(chosen, start);
  const scoped = project === null ? [] : repos.filter((r) => project.sources.some((s) => same(s.repo, r)));
  const [repo, setRepo] = useState(() => start?.repo ?? defaultRepo(repos, scoped, lastRepo) ?? "");
  const [picks, setPicks] = useState<NewIssuePicks>(() =>
    start === null ? { ...NO_PICKS, labels: startLabels(project, repo) } : start.picks,
  );
  const offer = useMemo(() => repoOffer(store, repo), [store, repo]);
  const labels = useRepoLabels(store, repo);

  // Another repository keeps each pick whose name exists there and drops the others; a pard
  // project's label for that repository starts picked.
  const changeRepo = (next: string) => {
    const kept = keepPicks(picks, repoOffer(store, next), knownLabels(store, next, []));
    setRepo(next);
    setPicks({ ...kept, labels: mergeLabels(startLabels(project, next), kept.labels) });
  };
  const pick = (change: Partial<NewIssuePicks>) => setPicks((now) => ({ ...now, ...change }));
  const leaving = leavesProject(project, repo, picks.labels);
  const addable = labels.filter((l) => !picks.labels.some((p) => same(p, l)));

  return (
    <div className="dialog-backdrop">
      <div className="scrim" data-state="open" />
      <section className="new-issue dialog" data-state="open" role="dialog" aria-modal="true" aria-label="New issue">
        <header className="new-issue-head">
          <Select
            className="chip-select"
            aria-label="Repository"
            value={repo}
            onChange={changeRepo}
            options={repos.map((r) => ({ value: r, label: r }))}
          />
          <span className="secondary" aria-hidden="true">
            ›
          </span>
          <span>New issue</span>
        </header>
        {start !== null && (
          <p className="problem new-issue-refused" role="alert">
            GitHub refused this issue: {start.reason}
          </p>
        )}
        <IssueEditor
          title={start?.title ?? ""}
          body={start?.body ?? ""}
          label="New issue"
          saveText="Create issue"
          discardText="Discard this issue?"
          changed={start === null ? hasTypedText : () => true}
          problem={(title) => draftProblem({ repo, title })}
          onSave={(title, body) => onCreate(draftOf(repo, title, body, picks))}
          onCancel={onCancel}
          extra={
            <div className="new-issue-chips">
              {offer.defaultStatus !== null && (
                <NameSelect
                  label="Status"
                  names={offer.statuses}
                  value={picks.status ?? offer.defaultStatus}
                  onChange={(status) => pick({ status })}
                />
              )}
              {offer.priorities.length > 0 && (
                <NameSelect
                  label="Priority"
                  names={offer.priorities}
                  none="No priority"
                  value={picks.priority}
                  onChange={(priority) => pick({ priority })}
                />
              )}
              {offer.estimates.length > 0 && (
                <NameSelect
                  label="Estimate"
                  names={offer.estimates}
                  none="No estimate"
                  value={picks.effort}
                  onChange={(effort) => pick({ effort })}
                />
              )}
              {offer.milestones.length > 0 && (
                <NameSelect
                  label="Milestone"
                  names={offer.milestones.map((m) => m.title)}
                  none="No milestone"
                  value={picks.milestone}
                  onChange={(milestone) => pick({ milestone })}
                />
              )}
              {(addable.length > 0 || picks.labels.length > 0) && (
                <div className="new-issue-labels" role="group" aria-label="Labels">
                  {picks.labels.map((name) => (
                    <button
                      key={name}
                      type="button"
                      className="pill new-issue-label"
                      aria-label={`Remove label ${name}`}
                      onClick={() => pick({ labels: picks.labels.filter((l) => l !== name) })}
                    >
                      <span className="pill-text">{name}</span>
                      <span aria-hidden="true">×</span>
                    </button>
                  ))}
                  {addable.length > 0 && (
                    <Select
                      className="chip-select"
                      aria-label="Add label"
                      value={NONE}
                      onChange={(name) => pick({ labels: [...picks.labels, name] })}
                      options={[{ value: NONE, label: "Add label" }, ...addable.map((l) => ({ value: l, label: l }))]}
                    />
                  )}
                </div>
              )}
              {leaving !== null && (
                <p className="new-issue-note secondary" role="status">
                  {leaving}
                </p>
              )}
            </div>
          }
          footer={
            <span className="new-issue-note secondary">
              {project === null ? "" : `In ${project.name}.`}
            </span>
          }
        />
      </section>
    </div>
  );
}

/** One of the form's menus, over names: the option picked is the name, `null` is "none" (or the default). */
function NameSelect({
  label,
  names,
  none,
  value,
  onChange,
}: {
  label: string;
  names: readonly string[];
  /** The label of the clearing choice; a field with no such choice (Status) leaves it out. */
  none?: string;
  value: string | null;
  onChange: (name: string | null) => void;
}) {
  const options = [...(none === undefined ? [] : [{ value: NONE, label: none }]), ...names.map((n) => ({ value: n, label: n }))];
  return (
    <Select
      className="chip-select"
      aria-label={label}
      value={value ?? NONE}
      onChange={(picked) => onChange(picked === NONE ? null : picked)}
      options={options}
    />
  );
}

/**
 * `Delete` on a new issue GitHub refused: asks before discarding it and its text. The focus
 * starts on Discard (`Enter`); `Esc` or Cancel keeps it.
 */
export function ConfirmDiscard({ onDiscard, onCancel }: { onDiscard: () => void; onCancel: () => void }) {
  const discard = useRef<HTMLButtonElement>(null);
  useLayoutEffect(() => discard.current?.focus(), []);
  return (
    <div className="dialog-backdrop">
      <div className="scrim" data-state="open" />
      <div
        className="confirm-discard dialog"
        data-state="open"
        role="alertdialog"
        aria-modal="true"
        aria-label="Discard this new issue?"
        onKeyDown={(e) => {
          if (!pressed(e, "dialog.cancel")) return;
          e.preventDefault();
          e.stopPropagation();
          onCancel();
        }}
      >
        <span>Discard this new issue? GitHub refused it, and its text is lost.</span>
        <span className="spacer" />
        <Tooltip label="Cancel" keys={chips("dialog.cancel")}>
          {(trigger) => (
            <button type="button" className="button tertiary" onClick={onCancel} {...trigger}>
              Cancel
            </button>
          )}
        </Tooltip>
        <Tooltip label="Discard" keys={chips("dialog.confirm")}>
          {(trigger) => (
            <button ref={discard} type="button" className="button secondary" onClick={onDiscard} {...trigger}>
              Discard
            </button>
          )}
        </Tooltip>
      </div>
    </div>
  );
}
