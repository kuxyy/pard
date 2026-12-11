import { memo, useDeferredValue, useEffect, useRef, type MouseEvent, type ReactNode } from "react";
import Markdown, { type Components } from "react-markdown";
import rehypeRaw from "rehype-raw";
import rehypeSanitize from "rehype-sanitize";
import remarkGfm from "remark-gfm";
import { Avatar } from "./Avatar.tsx";
import { PriorityIcon } from "../icons/PriorityIcon.tsx";
import { StatusIcon } from "../icons/StatusIcon.tsx";
import type { PriorityIconsView } from "../ipc/bindings.ts";
import type { Comment } from "../store/store.ts";
import { labelColor, longDate, type IssueDetail as Detail, type Related } from "./issue-detail.ts";
import { writeNote, type FieldRole } from "./field-edit.ts";
import { hasEdits } from "./issue-edit.ts";
import { IssueEditor } from "./IssueEditor.tsx";

interface Props {
  detail: Detail;
  /** Opens a linked issue the store holds, by key. */
  onOpen: (key: string) => void;
  onBack: () => void;
  /** A click on the status or priority value: opens its menu under it (`S` and `P` do too). */
  onEdit: (role: FieldRole, anchor: Element) => void;
  priorityIcons: PriorityIconsView;
  /** The title and description are in the editor (`E`). */
  editing: boolean;
  /** `Ctrl+Enter` in the editor. */
  onSaveText: (title: string, body: string) => void;
  /** `Esc` in the editor, or the discard confirmed. */
  onCancelEdit: () => void;
  /** The close or reopen button; `Shift+C` does the same. */
  onToggleState: () => void;
}

// GitHub-flavoured Markdown with GitHub's safe HTML subset: rehype-raw parses the raw HTML, then
// rehype-sanitize applies its default schema, which follows GitHub's. Scripts, event handlers and
// unsafe link protocols are removed; a disallowed tag such as <style> is dropped and its content
// stays as inert text. The order matters: sanitize must see what raw parsed.
// Links do not navigate the app's window: opening them in the browser arrives with an engine
// command for it.
const PLUGINS = [remarkGfm];
const HTML_PLUGINS = [rehypeRaw, rehypeSanitize];
const COMPONENTS: Components = {
  a: ({ href, children }) => (
    <a href={href} title={href} onClick={(e: MouseEvent) => e.preventDefault()}>
      {children}
    </a>
  ),
};

/**
 * The issue detail, read-only: title, key, state and the Markdown description, with the Project
 * fields, labels, links and the update date on the side. `Esc` goes back and `J`/`K` walk the
 * list's order; the list owns those keys, since it knows the order.
 */
export function IssueDetail({
  detail,
  onOpen,
  onBack,
  onEdit,
  priorityIcons,
  editing,
  onSaveText,
  onCancelEdit,
  onToggleState,
}: Props) {
  const { issue, key, status, priority, cycle, projects } = detail;
  const note = writeNote(detail.write);
  const issueNote = writeNote(issue.write);
  const scroller = useRef<HTMLDivElement>(null);

  // A new issue starts at its top, with the keys on the page; opened to edit (`E` on the list),
  // the editor has them.
  const editingNow = useRef(editing);
  useEffect(() => {
    editingNow.current = editing;
  });
  useEffect(() => {
    const el = scroller.current;
    if (!el) return;
    el.scrollTop = 0;
    if (!editingNow.current) el.focus();
  }, [key]);
  // Out of the editor, the keys go back to the page.
  const wasEditing = useRef(editing);
  useEffect(() => {
    if (wasEditing.current && !editing) scroller.current?.focus();
    wasEditing.current = editing;
  }, [editing]);

  return (
    <section className="issue-detail" aria-label={`Issue ${key}`}>
      <div className="detail-main" ref={scroller} tabIndex={-1}>
        <nav className="detail-crumbs secondary" aria-label="Breadcrumbs">
          <button type="button" className="crumb" onClick={onBack}>
            Issues
          </button>
          <span aria-hidden="true">›</span>
          <span className="mono">{key}</span>
          <span className="spacer" />
          {!editing && (
            <span className="detail-hint">
              <kbd className="key">E</kbd> edit <kbd className="key">J</kbd>
              <kbd className="key">K</kbd> next, previous <kbd className="key">Esc</kbd> back
            </span>
          )}
        </nav>
        {editing ? (
          <IssueEditor
            key={`edit ${key}`}
            title={issue.title}
            body={issue.body}
            label={`Edit ${key}`}
            saveText="Save"
            discardText="Discard your changes?"
            changed={(title, body) => hasEdits(issue, title, body)}
            problem={(title) => (title.trim() === "" ? "An issue needs a title." : null)}
            onSave={onSaveText}
            onCancel={onCancelEdit}
          />
        ) : (
          <>
            <h1 className="detail-title">{issue.title}</h1>
            <p className="detail-meta">
              <span className={issue.state === "Open" ? "state-badge open" : "state-badge closed"}>{issue.state}</span>
              <button
                type="button"
                className="button tertiary state-toggle"
                aria-keyshortcuts="Shift+C"
                onClick={onToggleState}
              >
                {issue.state === "Open" ? "Close issue" : "Reopen issue"} <kbd className="key">Shift</kbd>
                <kbd className="key">C</kbd>
              </button>
              {issueNote !== null && (
                <span className={`write-note inline ${issueNote.kind}`} role={issueNote.kind === "refused" ? "alert" : "status"}>
                  <span className={`write-mark ${issueNote.kind}`} aria-hidden="true" />
                  {issueNote.text}
                </span>
              )}
            </p>
            <div className="markdown" aria-label="Description">
              {issue.body.trim() === "" ? (
                // eslint-disable-next-line pard/empty-state -- a line in the description's place, not a screen
                <p className="secondary">No description.</p>
              ) : (
                <Markdown remarkPlugins={PLUGINS} rehypePlugins={HTML_PLUGINS} components={COMPONENTS}>
                  {issue.body}
                </Markdown>
              )}
            </div>
          </>
        )}
        <Comments key={key} comments={detail.comments} />
      </div>

      <aside className="detail-side" aria-label="Fields">
        <div className="side-group" aria-label="Properties">
          <h2 className="side-heading">Properties</h2>
          <Field name="Status">
            <EditButton role="Status" value={status ?? "No status"} onEdit={onEdit}>
              {status === null || detail.statusTone === null ? (
                <span className="secondary">No status</span>
              ) : (
                <>
                  <StatusIcon tone={detail.statusTone} />
                  {status}
                </>
              )}
            </EditButton>
          </Field>
          <Field name="Priority">
            <EditButton role="Priority" value={priority ?? "No priority"} onEdit={onEdit}>
              <PriorityIcon level={detail.priorityLevel} style={priorityIcons} />
              {priority ?? <span className="secondary">No priority</span>}
            </EditButton>
          </Field>
          {note !== null && (
            <p className={`write-note ${note.kind}`} role={note.kind === "refused" ? "alert" : "status"}>
              <span className={`write-mark ${note.kind}`} aria-hidden="true" />
              {note.text}
            </p>
          )}
          {cycle !== null && <Field name="Cycle">{cycle}</Field>}
          <Field name="Assignees">
            {issue.assignees.length === 0 ? (
              <span className="secondary">Unassigned</span>
            ) : (
              <ul className="assignee-list">
                {issue.assignees.map((a) => (
                  <li key={a.login} className="assignee">
                    <Avatar assignee={a} size={18} />
                    {a.login}
                  </li>
                ))}
              </ul>
            )}
          </Field>
          <Field name="Labels">
            {issue.labels.length === 0 ? (
              <span className="secondary">None</span>
            ) : (
              <ul className="labels">
                {issue.labels.map((l) => (
                  <li key={l.name} className="label">
                    <span
                      className="label-dot"
                      style={{ backgroundColor: labelColor(l.color) ?? "var(--text-muted)" }}
                      aria-hidden="true"
                    />
                    {l.name}
                  </li>
                ))}
              </ul>
            )}
          </Field>
          <Field name="Updated">{longDate(issue.updated_at)}</Field>
        </div>
        {projects.map((p) =>
          p.fields.length === 0 ? null : (
            <div key={p.projectId} className="side-group" aria-label={p.title}>
              <h2 className="side-heading">{p.title}</h2>
              {p.fields.map((f) => (
                <Field key={f.name} name={f.name}>
                  {f.value}
                </Field>
              ))}
            </div>
          ),
        )}
        <Links name="Sub-issues" links={detail.subIssues} onOpen={onOpen} />
        <Links name="Blocked by" links={detail.blockedBy} onOpen={onOpen} />
      </aside>
    </section>
  );
}

/** The status or priority value: a quiet button that opens its menu, as `S` or `P` does. */
function EditButton({
  role,
  value,
  onEdit,
  children,
}: {
  role: FieldRole;
  value: string;
  onEdit: (role: FieldRole, anchor: Element) => void;
  children: ReactNode;
}) {
  return (
    <button
      type="button"
      className="side-edit"
      data-edit={role}
      aria-label={`${role}: ${value}. Change`}
      aria-haspopup="dialog"
      aria-keyshortcuts={role === "Status" ? "S" : "P"}
      onClick={(e) => onEdit(role, e.currentTarget)}
    >
      {children}
    </button>
  );
}

function Field({ name, children }: { name: string; children: ReactNode }) {
  return (
    <div className="side-field">
      <span className="side-name">{name}</span>
      <span className="side-value">{children}</span>
    </div>
  );
}

function Links({ name, links, onOpen }: { name: string; links: Related[]; onOpen: (key: string) => void }) {
  if (links.length === 0) return null;
  return (
    <div className="side-group" aria-label={name}>
      <h2 className="side-heading">{name}</h2>
      <ul className="side-links">
        {links.map((l) =>
          l.key === null ? (
            <li key={l.nodeId} className="secondary">
              Not in the chosen sources
            </li>
          ) : (
            <li key={l.nodeId}>
              <button
                type="button"
                className="side-link"
                aria-label={`${l.key} ${l.title ?? ""}`}
                onClick={() => l.key !== null && onOpen(l.key)}
              >
                <span className="mono secondary">{l.key.slice(l.key.indexOf("/") + 1)}</span>
                <span className={l.state === "Closed" ? "side-link-title closed" : "side-link-title"}>{l.title}</span>
              </button>
            </li>
          ),
        )}
      </ul>
    </div>
  );
}

const NO_COMMENTS: readonly Comment[] = [];

/**
 * The issue's comments, oldest first, below the description; nothing at all when there are none.
 * The list renders just after the detail (a deferred value), so an issue with many comments still
 * opens at once; a new issue remounts it (`key`), so it never shows the previous issue's comments.
 */
function Comments({ comments }: { comments: readonly Comment[] }) {
  const shown = useDeferredValue(comments, NO_COMMENTS);
  if (comments.length === 0) return null;
  return (
    <section className="detail-comments" aria-label="Comments">
      <h2 className="detail-section-heading">
        Comments <span className="secondary">{comments.length}</span>
      </h2>
      <ol className="comment-list">
        {shown.map((c) => (
          <CommentItem key={c.node_id} comment={c} />
        ))}
      </ol>
    </section>
  );
}

/** One comment; a patch re-renders only the comments it replaced. */
const CommentItem = memo(function CommentItem({ comment: c }: { comment: Comment }) {
  return (
    <li className="comment" aria-label={`Comment by ${c.author_login}`}>
      <div className="comment-head">
        <Avatar assignee={{ login: c.author_login, avatar_url: c.author_avatar_url }} size={18} />
        <span className="comment-author">{c.author_login}</span>
        <time className="secondary" dateTime={c.created_at} title={c.created_at}>
          {longDate(c.created_at)}
        </time>
      </div>
      {c.body.trim() !== "" && (
        <div className="markdown comment-body">
          <Markdown remarkPlugins={PLUGINS} rehypePlugins={HTML_PLUGINS} components={COMPONENTS}>
            {c.body}
          </Markdown>
        </div>
      )}
    </li>
  );
});
