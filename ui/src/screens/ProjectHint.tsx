import { useState } from "react";
import { commands } from "../ipc/bindings.ts";
import { problemText } from "../ipc/use-event.ts";
import type { ProjectHint as Hint } from "./new-project.ts";

interface Props {
  hint: Hint;
  onDismiss: () => void;
}

/**
 * One line under the issue list about the Project just created in pard: while GitHub creates it,
 * why it failed, or, once created, the optional hint to turn on GitHub's auto-add in its
 * Workflows page (ADR-0013 decision 8). Never required; `Dismiss` hides it.
 */
export function ProjectHint({ hint, onDismiss }: Props) {
  const [problem, setProblem] = useState<string | null>(null);
  const open = (url: string) => {
    setProblem(null);
    commands.openWorkflows(url).catch((e: unknown) => setProblem(problemText(e)));
  };
  return (
    <div className="project-hint" role="status" aria-label="New Project">
      {hint.kind === "creating" && <span>Creating the Project “{hint.title}” on GitHub…</span>}
      {hint.kind === "retrying" && (
        <span>
          Creating the Project “{hint.title}”: GitHub could not be reached ({hint.error}). Trying again.
        </span>
      )}
      {hint.kind === "refused" && (
        <span className="problem">
          GitHub refused to create the Project “{hint.title}”: {hint.reason}
        </span>
      )}
      {hint.kind === "created" && (
        <>
          <span>
            Project “{hint.title}” created. Optional: GitHub can add new issues to it by itself.
          </span>
          <button type="button" className="button tertiary" onClick={() => open(hint.workflows)}>
            Turn on auto-add in Workflows ↗
          </button>
        </>
      )}
      {problem !== null && (
        <span className="problem" role="alert">
          {problem}
        </span>
      )}
      <span className="spacer" />
      {hint.kind !== "creating" && hint.kind !== "retrying" && (
        <button type="button" className="button tertiary" onClick={onDismiss}>
          Dismiss
        </button>
      )}
    </div>
  );
}
