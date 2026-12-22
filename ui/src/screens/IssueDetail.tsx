import { Fragment, useLayoutEffect, useRef, type ReactNode } from "react";
import { Avatar } from "./Avatar.tsx";
import { PriorityIcon } from "../icons/PriorityIcon.tsx";
import { StatusIcon } from "../icons/StatusIcon.tsx";
import type { PriorityIconsView } from "../ipc/bindings.ts";
import { IssueComments } from "./IssueComments.tsx";
import type { CommentWrites } from "./use-comment-writes.ts";
import { labelColor, longDate, type IssueDetail as Detail, type Related } from "./issue-detail.ts";
import { writeNote } from "./field-edit.ts";
import type { PlanningField, PriorityHint } from "./planning.ts";
import { hasEdits } from "./issue-edit.ts";
import { EditableBody, EditableTitle, EditBar, useInPlaceText, type EditAt } from "../editor/EditableText.tsx";
import { LinkedPullRequests } from "./LinkedPullRequests.tsx";
import { Tooltip } from "./Tooltip.tsx";
import type { PullRequest } from "../store/store.ts";
import { useMediaQuery } from "./use-media-query.ts";
import { useHints } from "../shortcuts/Keys.tsx";
import { isTyping } from "../shortcuts/go.ts";
import { hint } from "../shortcuts/hint-store.ts";
import { ariaKeys, chips, keyText, pressed, type ShortcutId } from "../shortcuts/registry.ts";

/** The same width at which the CSS puts the side column under the description. */
const NARROW = "(max-width: 960px)";

interface Props {
  detail: Detail;
  /** Opens a linked issue the store holds, by key. */
  onOpen: (key: string) => void;
  onBack: () => void;
  /** A click on a planning value: opens its menu under it (`S`, `P`, `M` and `Shift+E` do too). */
  onEdit: (field: PlanningField, anchor: Element) => void;
  /** Owners of the issue's repository with no Priority field: one line under the priority row. */
  hints?: readonly PriorityHint[];
  /** The hint's link. */
  onHint?: (hint: PriorityHint) => void;
  onMembership: (field: "labels" | "assignees", anchor: Element) => void;
  priorityIcons: PriorityIconsView;
  /** The title and description are in the editor (`E`). */
  editing: boolean;
  /** A click on the description: opens the editor with the cursor at that place of the text. */
  onEditText?: (at: EditAt) => void;
  /** Where the cursor starts in the editor, when a click on the description opened it. */
  editAt?: EditAt | null;
  /** `Ctrl+Enter` in the editor. */
  onSaveText: (title: string, body: string) => void;
  /** `Esc` in the editor, or the discard confirmed. */
  onCancelEdit: () => void;
  /** Puts back the title and description from before the last save; left out, there is none. */
  onUndoEdit?: () => void;
  /** The close or reopen button; `Shift+C` does the same. */
  onToggleState: () => void;
  /** Post, edit and delete comments (`IssueComments.tsx`). */
  commentWrites: CommentWrites;
  /** The pull requests that close this issue, as their current summaries. */
  pullRequests?: readonly PullRequest[];
  /** Opens a linked pull request, by key. */
  onOpenPr?: (key: string) => void;
  /**
   * Shown beside the list (Split) while the list has the keys: it takes neither the focus nor the
   * keys, and has no Back, since the list is right there.
   */
  embedded?: boolean;
}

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
  hints = [],
  onHint = () => {},
  onMembership,
  priorityIcons,
  editing,
  onEditText,
  editAt = null,
  onSaveText,
  onCancelEdit,
  onUndoEdit,
  onToggleState,
  commentWrites,
  pullRequests = [],
  onOpenPr = () => {},
  embedded = false,
}: Props) {
  const { issue, key, status, priority, estimate, milestone } = detail;
  const issueNote = writeNote(issue.write);
  const scroller = useRef<HTMLDivElement>(null);
  // Beside the list the pane keeps the wide layout.
  const narrow = useMediaQuery(NARROW) && !embedded;
  // The editor has no hint line: its buttons name their keys.
  useHints("over", editing || embedded ? [] : [
    hint("edit", "detail.edit"),
    hint("next, previous", "detail.next", "detail.previous"),
    hint("comment", "detail.comment"),
    hint("back", "detail.back"),
    ...(onUndoEdit === undefined ? [] : [hint("undo edit", "detail.undoEdit")]),
  ]);
  useLayoutEffect(() => {
    if (onUndoEdit === undefined || editing) return;
    const onKey = (e: KeyboardEvent) => {
      if (!pressed(e, "detail.undoEdit") || e.defaultPrevented || isTyping(e.target)) return;
      if (e.target instanceof Element && e.target.closest('[role="dialog"], [role="alertdialog"], [role="menu"], [role="listbox"]')) return;
      e.preventDefault();
      onUndoEdit();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onUndoEdit, editing]);

  // A new issue starts at its top, with the keys on the page; opened to edit (`E` on the list),
  // the editor has them.
  const editingNow = useRef(editing);
  const embeddedNow = useRef(embedded);
  useLayoutEffect(() => {
    editingNow.current = editing;
    embeddedNow.current = embedded;
  });
  useLayoutEffect(() => {
    const el = scroller.current;
    if (!el) return;
    el.scrollTop = 0;
    // In a narrow window the whole issue scrolls, not the description alone.
    if (el.parentElement) el.parentElement.scrollTop = 0;
    if (!editingNow.current && !embeddedNow.current) el.focus();
  }, [key]);
  // From beside the list to open (`Enter` on a row): the keys come here.
  const wasEmbedded = useRef(embedded);
  useLayoutEffect(() => {
    if (wasEmbedded.current && !embedded && !editingNow.current) scroller.current?.focus();
    wasEmbedded.current = embedded;
  }, [embedded]);
  // Out of the editor, the keys go back to the page.
  const wasEditing = useRef(editing);
  useLayoutEffect(() => {
    // Unless something else was clicked: then the keys stay there.
    const lost = document.activeElement === null || document.activeElement === document.body;
    if (wasEditing.current && !editing && lost) scroller.current?.focus();
    wasEditing.current = editing;
  }, [editing]);

  const text = useInPlaceText({
    editing,
    title: issue.title,
    body: issue.body,
    problem: (title) => (title.trim() === "" ? "An issue needs a title." : null),
    changed: (title, body) => hasEdits(issue, title, body),
    onSave: onSaveText,
    onCancel: onCancelEdit,
    at: editAt,
  });

  const priorityHint = hints.map((hint) => (
    <p key={hint.owner} className="side-hint secondary">
      <button type="button" className="side-hint-link" onClick={() => onHint(hint)}>
        {hint.text}
      </button>
      <span> then press {keyText("app.sync")}</span>
    </p>
  ));

  return (
    <section className="issue-detail" aria-label={`Issue ${key}`} {...text.focusProps}>
      <div className="detail-main" ref={scroller} tabIndex={-1}>
        <div className="in-place" role={editing ? "form" : undefined} aria-label={editing ? `Edit ${key}` : undefined}>
        {editing && <EditBar edit={text} saveText="Save" discardText="Discard your changes?" />}
        <nav className="detail-crumbs secondary" aria-label="Breadcrumbs">
          {!embedded && (
            <>
              <button type="button" className="crumb" onClick={onBack}>
                Issues
              </button>
              <span aria-hidden="true">›</span>
            </>
          )}
          <span className="id">{key}</span>
          <span className="spacer" />
        </nav>
        <EditableTitle
          value={text.title}
          editing={editing}
          onChange={text.setTitle}
          onEdit={onEditText && (() => onEditText("title"))}
          onSubmit={text.save}
          onCancel={text.leave}
          onNext={() => text.bodyRef.current?.focus(0)}
          onUndo={text.undoTitle}
          onRedo={text.redoTitle}
          label="Title"
          inputRef={text.titleRef}
        />
        <p className="detail-meta">
          <span className={issue.state === "Open" ? "state-badge open" : "state-badge closed"}>{issue.state}</span>
          <Tooltip label={issue.state === "Open" ? "Close issue" : "Reopen issue"} keys={chips("detail.toggleState")}>
            {(trigger) => (
              <button
                type="button"
                className="button tertiary state-toggle"
                aria-keyshortcuts={ariaKeys("detail.toggleState")}
                onClick={onToggleState}
                {...trigger}
              >
                {issue.state === "Open" ? "Close issue" : "Reopen issue"}
              </button>
            )}
          </Tooltip>
          {issueNote !== null && (
            <span className={`write-note inline ${issueNote.kind}`} role={issueNote.kind === "refused" ? "alert" : "status"}>
              <span className={`write-mark ${issueNote.kind}`} aria-hidden="true" />
              {issueNote.text}
            </span>
          )}
          {narrow && <span className="detail-updated secondary">Updated {longDate(issue.updated_at)}</span>}
        </p>
        {narrow && (
          <>
            <PropertyPills detail={detail} priorityIcons={priorityIcons} onEdit={onEdit} onMembership={onMembership} />
            {priorityHint}
          </>
        )}
        <EditableBody
          value={text.body}
          editing={editing}
          onChange={text.setBody}
          onEdit={onEditText}
          onSubmit={text.save}
          onCancel={text.leave}
          label="Description"
          placeholder="Add description…"
          // eslint-disable-next-line pard/empty-state -- a line in the description's place, not a screen
          empty={<p className="secondary">No description.</p>}
          cursor={typeof editAt === "number" ? editAt : undefined}
          editorRef={text.bodyRef}
        />
        </div>
        <IssueComments
          key={key}
          issue={issue}
          comments={detail.comments}
          writes={commentWrites}
          onLeave={() => scroller.current?.focus()}
        />
      </div>

      {(!narrow || pullRequests.length + detail.subIssues.length + detail.blockedBy.length > 0) && (
        <aside className="detail-side" aria-label="Fields">
          {!narrow && (
            <div className="side-group" aria-label="Properties">
              <h2 className="side-heading">Properties</h2>
              <Field name="Status">
                <EditButton field="Status" value={status ?? "No status"} onEdit={onEdit}>
                  {status === null || detail.statusTone === null ? (
                    <span className="secondary">None</span>
                  ) : (
                    <>
                      <StatusIcon tone={detail.statusTone} />
                      {status}
                    </>
                  )}
                </EditButton>
              </Field>
              <Field name="Priority">
                <EditButton field="Priority" value={priority ?? "none"} onEdit={onEdit}>
                  {priority === null ? (
                    <span className="secondary">None</span>
                  ) : (
                    <>
                      <PriorityIcon level={detail.priorityLevel} style={priorityIcons} />
                      {priority}
                    </>
                  )}
                </EditButton>
              </Field>
              {priorityHint}
              <Field name="Estimate">
                <EditButton field="Estimate" value={estimate ?? "none"} onEdit={onEdit}>
                  {estimate ?? <span className="secondary">None</span>}
                </EditButton>
              </Field>
              <Field name="Milestone">
                <EditButton field="Milestone" value={milestone?.title ?? "none"} onEdit={onEdit}>
                  {milestone === null ? (
                    <span className="secondary">None</span>
                  ) : (
                    <>
                      {milestone.title}
                      {milestone.detail !== null && (
                        <span className={milestone.overdue ? "side-due overdue" : "side-due secondary"}>{milestone.detail}</span>
                      )}
                    </>
                  )}
                </EditButton>
              </Field>
              <Field name="Assignees" edit="Assignees" onChange={(anchor) => onMembership("assignees", anchor)}>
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
              <Field name="Labels" edit="Labels" onChange={(anchor) => onMembership("labels", anchor)}>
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
          )}
          <LinkedPullRequests prs={pullRequests} onOpen={onOpenPr} />
          <Links name="Sub-issues" links={detail.subIssues} onOpen={onOpen} />
          <Links name="Blocked by" links={detail.blockedBy} onOpen={onOpen} />
        </aside>
      )}
    </section>
  );
}

const FIELD_KEYS = {
  Status: "detail.status",
  Priority: "detail.priority",
  Estimate: "detail.estimate",
  Milestone: "detail.milestone",
} as const;

/** A planning value: a quiet button that opens its menu, as `S`, `P`, `M` or `Shift+E` does. */
function EditButton({
  field,
  value,
  onEdit,
  children,
}: {
  field: PlanningField;
  value: string;
  onEdit: (field: PlanningField, anchor: Element) => void;
  children: ReactNode;
}) {
  return (
    <Tooltip label={`Change ${field.toLowerCase()}`} keys={chips(FIELD_KEYS[field])}>
      {(trigger) => (
        <button
          type="button"
          className="side-edit"
          data-edit={field}
          aria-label={`${field}: ${value}. Change`}
          aria-haspopup="dialog"
          aria-keyshortcuts={ariaKeys(FIELD_KEYS[field])}
          onClick={(e) => onEdit(field, e.currentTarget)}
          {...trigger}
        >
          {children}
        </button>
      )}
    </Tooltip>
  );
}

/** One property as a pill, in a narrow window: the value, or the property's name when it has none. */
function PropertyPill({
  name,
  label,
  edit,
  shortcut,
  onClick,
  children,
}: {
  /** The property's name, shown in place of a missing value. */
  name: string;
  label: string;
  edit: string;
  shortcut: ShortcutId;
  onClick: (anchor: Element) => void;
  children: ReactNode | null;
}) {
  return (
    <Tooltip label={`Change ${name.toLowerCase()}`} keys={chips(shortcut)}>
      {(trigger) => (
        <button
          type="button"
          className="pill property-pill hoverable"
          data-edit={edit}
          aria-label={label}
          aria-haspopup="dialog"
          aria-keyshortcuts={ariaKeys(shortcut)}
          onClick={(e) => onClick(e.currentTarget)}
          {...trigger}
        >
          {children ?? <span className="pill-text property-unset">{name}</span>}
        </button>
      )}
    </Tooltip>
  );
}

/** The labels or assignees a pill names before it counts the rest. */
const NAMED = 2;

function PropertyPills({
  detail,
  priorityIcons,
  onEdit,
  onMembership,
}: {
  detail: Detail;
  priorityIcons: PriorityIconsView;
  onEdit: Props["onEdit"];
  onMembership: Props["onMembership"];
}) {
  const { issue, status, priority, estimate, milestone } = detail;
  const planning = (field: PlanningField, value: string) => ({
    name: field,
    label: `${field}: ${value}. Change`,
    edit: field,
    shortcut: FIELD_KEYS[field],
    onClick: (anchor: Element) => onEdit(field, anchor),
  });
  const membership = (name: "Assignees" | "Labels") => ({
    name,
    label: `Change ${name.toLowerCase()}`,
    edit: name,
    shortcut: name === "Labels" ? ("detail.labels" as const) : ("detail.assignees" as const),
    onClick: (anchor: Element) => onMembership(name === "Labels" ? "labels" : "assignees", anchor),
  });
  const more = (count: number) => (count > NAMED ? <span className="pill-text">+{count - NAMED}</span> : null);
  return (
    <div className="property-pills" role="group" aria-label="Properties">
      <PropertyPill {...planning("Status", status ?? "No status")}>
        {status === null || detail.statusTone === null ? null : (
          <>
            <StatusIcon tone={detail.statusTone} />
            <span className="pill-text">{status}</span>
          </>
        )}
      </PropertyPill>
      <PropertyPill {...planning("Priority", priority ?? "none")}>
        {priority === null ? null : (
          <>
            <PriorityIcon level={detail.priorityLevel} style={priorityIcons} />
            <span className="pill-text">{priority}</span>
          </>
        )}
      </PropertyPill>
      <PropertyPill {...planning("Estimate", estimate ?? "none")}>
        {estimate === null ? null : <span className="pill-text">{estimate}</span>}
      </PropertyPill>
      <PropertyPill {...planning("Milestone", milestone?.title ?? "none")}>
        {milestone === null ? null : (
          <>
            <span className="pill-text">{milestone.title}</span>
            {milestone.detail !== null && (
              <span className={milestone.overdue ? "pill-text side-due overdue" : "pill-text side-due secondary"}>
                {milestone.detail}
              </span>
            )}
          </>
        )}
      </PropertyPill>
      <PropertyPill {...membership("Assignees")}>
        {issue.assignees.length === 0 ? null : (
          <>
            {issue.assignees.slice(0, NAMED).map((a) => (
              <Avatar key={a.login} assignee={a} size={16} />
            ))}
            <span className="pill-text">{issue.assignees.slice(0, NAMED).map((a) => a.login).join(", ")}</span>
            {more(issue.assignees.length)}
          </>
        )}
      </PropertyPill>
      <PropertyPill {...membership("Labels")}>
        {issue.labels.length === 0 ? null : (
          <>
            {issue.labels.slice(0, NAMED).map((l) => (
              <Fragment key={l.name}>
                <span className="label-dot" style={{ backgroundColor: labelColor(l.color) ?? "var(--text-muted)" }} aria-hidden="true" />
                <span className="pill-text">{l.name}</span>
              </Fragment>
            ))}
            {more(issue.labels.length)}
          </>
        )}
      </PropertyPill>
    </div>
  );
}

function Field({ name, edit, onChange, children }: {
  name: string;
  edit?: string;
  onChange?: (anchor: Element) => void;
  children: ReactNode;
}) {
  return (
    <div className="side-field">
      <span className="side-name">
        {onChange ? (
          <Tooltip label={`Change ${name.toLowerCase()}`} keys={chips(edit === "Labels" ? "detail.labels" : "detail.assignees")}>
            {(trigger) => (
              <button type="button" className="side-edit" data-edit={edit}
                aria-label={`Change ${name.toLowerCase()}`} aria-haspopup="dialog"
                aria-keyshortcuts={ariaKeys(edit === "Labels" ? "detail.labels" : "detail.assignees")}
                onClick={(e) => onChange(e.currentTarget)}
                {...trigger}
              >
                {name}
              </button>
            )}
          </Tooltip>
        ) : name}
      </span>
      <span className="side-value">
        {children}
      </span>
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
                <span className="id secondary">{l.key.slice(l.key.indexOf("/") + 1)}</span>
                <Tooltip label={l.title ?? undefined} truncated>
                  {(trigger) => (
                    <span className={l.state === "Closed" ? "side-link-title closed" : "side-link-title"} {...trigger}>{l.title}</span>
                  )}
                </Tooltip>
              </button>
            </li>
          ),
        )}
      </ul>
    </div>
  );
}
