import { useLayoutEffect, useRef } from "react";
import Markdown from "react-markdown";
import { commands } from "../ipc/bindings.ts";
import { problemText } from "../ipc/use-event.ts";
import type { Project } from "../store/store.ts";
import { MARKDOWN } from "./IssueDetail.tsx";
import { IssueEditor } from "./IssueEditor.tsx";
import { EmptyState } from "./EmptyState.tsx";
import { Tooltip } from "./Tooltip.tsx";
import { writeNote } from "./field-edit.ts";
import { readmeText } from "./overview.ts";
import { isTyping } from "../shortcuts/go.ts";
import { useHints } from "../shortcuts/Keys.tsx";
import { hint } from "../shortcuts/hint-store.ts";
import { ariaKeys, chips, keyText, pressed } from "../shortcuts/registry.ts";
import "./ProjectOverview.css";

interface Props {
  /** `undefined` until the engine sent it. */
  project: Project | undefined;
  editing: boolean;
  /** A dialog, a menu or the palette holds the keys. */
  keysOff: boolean;
  onEdit: () => void;
  onSave: (readme: string) => void;
  onCancel: () => void;
  onProblem: (text: string) => void;
}

/**
 * A Project's Overview: its short description, linked repositories and readme, which `E` edits.
 */
export function ProjectOverview({ project, editing, keysOff, onEdit, onSave, onCancel, onProblem }: Props) {
  const page = useRef<HTMLElement>(null);
  const loaded = project !== undefined;
  useHints("over", editing || !loaded ? [] : [hint("edit", "overview.edit")]);

  // The page takes the keys, to scroll, unless the tab row has them; also back from the editor.
  useLayoutEffect(() => {
    if (!editing && !document.activeElement?.closest(".project-tabs")) page.current?.focus();
  }, [editing]);

  useLayoutEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (keysOff || editing || !loaded || e.defaultPrevented || isTyping(e.target)) return;
      if (!pressed(e, "overview.edit")) return;
      e.preventDefault();
      onEdit();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [keysOff, editing, loaded, onEdit]);

  if (project === undefined) {
    return (
      <section ref={page} className="project-overview" aria-label="Overview" tabIndex={-1}>
        <EmptyState title="Loading overview" text="Waiting for the first read of this Project." />
      </section>
    );
  }
  const readme = readmeText(project);
  const note = writeNote(project.write);
  const url = project.url;
  return (
    <section ref={page} className="project-overview" aria-label="Overview" tabIndex={-1}>
      <header className="overview-head">
        {project.short_description !== null && <p className="overview-description">{project.short_description}</p>}
        <div className="overview-actions">
          {!editing && (
            <Tooltip label="Edit overview" keys={chips("overview.edit")}>
              {(trigger) => (
                <button
                  type="button"
                  className="button secondary"
                  aria-keyshortcuts={ariaKeys("overview.edit")}
                  onClick={onEdit}
                  {...trigger}
                >
                  Edit
                </button>
              )}
            </Tooltip>
          )}
          {url !== null && (
            <button
              type="button"
              className="button tertiary"
              onClick={() => void commands.openOnGithub(url).catch((e: unknown) => onProblem(problemText(e)))}
            >
              Open on GitHub
            </button>
          )}
        </div>
        {project.repositories.length > 0 && (
          <ul className="overview-repos" aria-label="Linked repositories">
            {project.repositories.map((repo) => (
              <li key={repo} className="pill">
                <span className="pill-text">{repo}</span>
              </li>
            ))}
          </ul>
        )}
        {note !== null && (
          <p className={`write-note ${note.kind}`} role={note.kind === "refused" ? "alert" : "status"}>
            <span className={`write-mark ${note.kind}`} aria-hidden="true" />
            {note.text}
          </p>
        )}
      </header>
      {editing ? (
        <IssueEditor
          title=""
          body={readme}
          label="Edit overview"
          bodyOnly={{ label: "Readme", placeholder: "Write what this Project is about, in Markdown…" }}
          saveText="Save"
          discardText="Discard your changes?"
          changed={(_, body) => body !== readme}
          problem={() => null}
          onSave={(_, body) => onSave(body)}
          onCancel={onCancel}
        />
      ) : readme.trim() === "" ? (
        <div className="overview-empty">
          <EmptyState
            title="No overview yet"
            text={`This Project has no overview yet. Press ${keyText("overview.edit")} to write its readme.`}
          />
        </div>
      ) : (
        <div className="markdown" aria-label="Readme">
          <Markdown
            remarkPlugins={MARKDOWN.remarkPlugins}
            rehypePlugins={MARKDOWN.rehypePlugins}
            components={MARKDOWN.components}
          >
            {readme}
          </Markdown>
        </div>
      )}
    </section>
  );
}
