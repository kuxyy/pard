import { useLayoutEffect, useRef, useState, useMemo } from "react";
import type { Project } from "../store/store.ts";
import { IssueEditor } from "./IssueEditor.tsx";
import {
  defaultRepo,
  draftProblem,
  hasTypedText,
  initialPick,
  priorityChoices,
  startRepos,
  statusChoices,
  targetProject,
  type NewIssueChoice,
  type NewIssueDraft,
  type NewIssuePick,
  type NewIssueStart,
} from "./new-issue.ts";
import { Tooltip } from "./Tooltip.tsx";
import { Select } from "./Select.tsx";
import { chips, pressed } from "../shortcuts/registry.ts";

interface Props {
  /** Where the issue can go, in order (`repoChoices`). */
  repos: readonly string[];
  /** The chosen Projects the store holds, in source order. */
  projects: readonly Project[];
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

/** The form value of the "none" choice of a menu: an option id is never empty. */
const NONE = "";

/**
 * The new-issue form (`C`; Figma `96:4315`): a dialog over the list with the repository, the
 * title, a plain Markdown description and, when a chosen Project links the repository, its
 * status and priority. `Ctrl+Enter` creates, `Esc` leaves and asks first when text would be lost.
 * Opened again on a refused issue, leaving always asks: it discards that issue too.
 */
export function NewIssue({ repos: chosen, projects, lastRepo, start, onCreate, onCancel }: Props) {
  const repos = startRepos(chosen, start);
  const [repo, setRepo] = useState(() => start?.repo ?? defaultRepo(repos, projects, lastRepo) ?? "");
  const project = useMemo(() => targetProject(repo, projects), [repo, projects]);
  // The picks, kept per Project: a repository in another Project starts on that one's defaults.
  const [picks, setPicks] = useState<Record<string, NewIssuePick>>({});
  const pick = project === null ? null : (picks[project.id] ?? initialPick(project, start));
  const setPick = (change: Partial<NewIssuePick>) => {
    if (project === null || pick === null) return;
    setPicks((all) => ({ ...all, [project.id]: { ...pick, ...change } }));
  };

  const draft = (title: string, body: string): NewIssueDraft => ({
    repo,
    title,
    body,
    project,
    statusId: pick?.status ?? null,
    statusPicked: pick?.statusPicked ?? false,
    priorityId: pick?.priority ?? null,
  });

  const projectName = project?.title || "its Project";
  return (
    <div className="dialog-backdrop">
      <div className="scrim" data-state="open" />
      <section className="new-issue dialog" data-state="open" role="dialog" aria-modal="true" aria-label="New issue">
        <header className="new-issue-head">
          <Select
            className="chip-select"
            aria-label="Repository"
            value={repo}
            onChange={setRepo}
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
          onSave={(title, body) => onCreate(draft(title, body))}
          onCancel={onCancel}
          extra={
            project !== null && pick !== null ? (
              <div className="new-issue-chips">
                <ChoiceSelect
                  label="Status"
                  choices={statusChoices(project)}
                  value={pick.status}
                  onChange={(status) => setPick({ status, statusPicked: true })}
                />
                <ChoiceSelect
                  label="Priority"
                  choices={priorityChoices(project)}
                  value={pick.priority}
                  onChange={(priority) => setPick({ priority })}
                />
              </div>
            ) : null
          }
          footer={
            <span className="new-issue-note secondary">
              {project === null
                ? `${repo || "This repository"} is in no chosen Project: the issue is created without one.`
                : `Goes into ${projectName}.`}
            </span>
          }
        />
      </section>
    </div>
  );
}

function ChoiceSelect({
  label,
  choices,
  value,
  onChange,
}: {
  label: string;
  choices: readonly NewIssueChoice[];
  value: string | null;
  onChange: (id: string | null) => void;
}) {
  return (
    <Select
      className="chip-select"
      aria-label={label}
      value={value ?? NONE}
      onChange={(picked) => onChange(picked === NONE ? null : picked)}
      options={choices.map((c) => ({ value: c.id ?? NONE, label: c.name }))}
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
