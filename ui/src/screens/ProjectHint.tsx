import type { ProjectHint as Hint } from "./new-project.ts";

interface Props {
  hint: Hint;
  onDismiss: () => void;
  onOpenSources: () => void;
}

/**
 * One line under the issue list about the Project just created in pard: while GitHub creates it,
 * why it failed, or, once created, where its auto-add settings are: the sources picker, which
 * also links to GitHub's own auto-add (ADR-0013 decisions 6 and 8; GitHub's auto-add is never a
 * step, owner, 2026-12-11). Never required; `Dismiss` hides it.
 */
export function ProjectHint({ hint, onDismiss, onOpenSources }: Props) {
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
          <span>Project “{hint.title}” created. How new issues get into it is set in Sources.</span>
          <button type="button" className="button tertiary" onClick={onOpenSources}>
            Open Sources
          </button>
        </>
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
