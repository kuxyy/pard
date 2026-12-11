import { useMemo, useState } from "react";
import type { Project } from "../store/store.ts";
import { IssueEditor } from "./IssueEditor.tsx";
import {
  defaultRepo,
  defaultStatus,
  draftProblem,
  hasTypedText,
  priorityChoices,
  statusChoices,
  targetProject,
  type NewIssueChoice,
  type NewIssueDraft,
} from "./new-issue.ts";

interface Props {
  /** Where the issue can go, in order (`repoChoices`). */
  repos: readonly string[];
  /** The chosen Projects the store holds, in source order. */
  projects: readonly Project[];
  /** The repository the last issue went to, if any. */
  lastRepo: string | null;
  onCreate: (draft: NewIssueDraft) => void;
  onCancel: () => void;
}

/** The form value of the "none" choice of a menu: an option id is never empty. */
const NONE = "";

/**
 * The new-issue form (`C`; Figma `96:4315`): a dialog over the list with the repository, the
 * title, a plain Markdown description and, when a chosen Project links the repository, its
 * status and priority. `Ctrl+Enter` creates, `Esc` leaves and asks first when text would be lost.
 */
export function NewIssue({ repos, projects, lastRepo, onCreate, onCancel }: Props) {
  const [repo, setRepo] = useState(() => defaultRepo(repos, projects, lastRepo) ?? "");
  const project = useMemo(() => targetProject(repo, projects), [repo, projects]);
  // The picks, kept per Project: a repository in another Project starts on that one's defaults.
  const [picks, setPicks] = useState<Record<string, { status: string | null; priority: string | null }>>({});
  const pick = project === null ? null : (picks[project.id] ?? { status: defaultStatus(project), priority: null });
  const setPick = (change: Partial<{ status: string | null; priority: string | null }>) => {
    if (project === null || pick === null) return;
    setPicks((all) => ({ ...all, [project.id]: { ...pick, ...change } }));
  };

  const draft = (title: string, body: string): NewIssueDraft => ({
    repo,
    title,
    body,
    project,
    statusId: pick?.status ?? null,
    priorityId: pick?.priority ?? null,
  });

  const projectName = project?.title || "its Project";
  return (
    <div className="dialog-backdrop">
      <section className="new-issue" role="dialog" aria-modal="true" aria-label="New issue">
        <header className="new-issue-head">
          <select
            className="chip-select"
            aria-label="Repository"
            value={repo}
            onChange={(e) => setRepo(e.target.value)}
          >
            {repos.map((r) => (
              <option key={r} value={r}>
                {r}
              </option>
            ))}
          </select>
          <span className="secondary" aria-hidden="true">
            ›
          </span>
          <span>New issue</span>
        </header>
        <IssueEditor
          title=""
          body=""
          label="New issue"
          saveText="Create issue"
          discardText="Discard this issue?"
          changed={hasTypedText}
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
                  onChange={(status) => setPick({ status })}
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
    <select
      className="chip-select"
      aria-label={label}
      value={value ?? NONE}
      onChange={(e) => onChange(e.target.value === NONE ? null : e.target.value)}
    >
      {choices.map((c) => (
        <option key={c.id ?? NONE} value={c.id ?? NONE}>
          {c.name}
        </option>
      ))}
    </select>
  );
}
