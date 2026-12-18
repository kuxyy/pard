import { useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { MarkdownEditor, type MarkdownEditorHandle } from "../editor/index.ts";
import { editorAction } from "./issue-edit.ts";
import { Tooltip } from "./Tooltip.tsx";
import { chips } from "../shortcuts/registry.ts";

interface Props {
  /** The texts the editor starts with. */
  title: string;
  body: string;
  /** Labels the editor for screen readers: `Edit kuxyy/pard#12`. */
  label: string;
  /** `Ctrl+Enter` or the save button, with what the fields hold. */
  onSave: (title: string, body: string) => void;
  /** `Esc` with nothing typed, or the discard confirmed. */
  onCancel: () => void;
  /** Whether the fields hold text that leaving would drop. */
  changed: (title: string, body: string) => boolean;
  /** Under the fields, before the buttons. */
  footer?: ReactNode;
  /** The save button's words. */
  saveText: string;
  /** Why it cannot be saved yet, shown under the fields; `null` when it can. */
  problem: (title: string, body: string) => string | null;
  /** The question asked before dropping typed text. */
  discardText: string;
  /** Fields shown above the footer, such as the new issue's status and priority. */
  extra?: ReactNode;
  /** A body alone, such as a Project's readme: no title field, and the body takes the focus. */
  bodyOnly?: { label: string; placeholder: string };
  /** Where in the body the cursor starts, when a click on the description opened the editor: the title is skipped. */
  bodyCursor?: number;
}

/**
 * A title field and a plain Markdown body (the rich editor is milestone 11). `Ctrl+Enter`
 * (`Cmd+Enter` on macOS) saves; `Esc` leaves, and asks first when it would drop typed text:
 * `Enter` then discards, `Esc` goes back to the text. Used to edit an issue in the detail and to
 * write a new one.
 */
export function IssueEditor({
  title: startTitle,
  body: startBody,
  label,
  onSave,
  onCancel,
  changed,
  footer,
  saveText,
  problem,
  discardText,
  extra,
  bodyOnly,
  bodyCursor,
}: Props) {
  const [title, setTitle] = useState(startTitle);
  const [body, setBody] = useState(startBody);
  const [asking, setAsking] = useState(false);
  const [shownProblem, setShownProblem] = useState<string | null>(null);
  const titleField = useRef<HTMLInputElement>(null);
  const bodyField = useRef<MarkdownEditorHandle>(null);
  const discard = useRef<HTMLButtonElement>(null);
  // Where the text was when the question opened, to go back to it.
  const lastField = useRef<HTMLElement | null>(null);

  const focusFirst = () => (titleField.current ?? bodyField.current)?.focus();
  useLayoutEffect(() => {
    if (bodyCursor !== undefined || titleField.current === null) {
      bodyField.current?.focus(bodyCursor);
      return;
    }
    titleField.current.focus();
    titleField.current.select();
    // eslint-disable-next-line react-hooks/exhaustive-deps -- where the editor starts is read once
  }, []);
  useLayoutEffect(() => {
    if (asking) discard.current?.focus();
  }, [asking]);

  const save = () => {
    const why = problem(title, body);
    setShownProblem(why);
    if (why === null) onSave(title, body);
    else focusFirst();
  };
  const keepEditing = () => {
    setAsking(false);
    if (lastField.current !== null) lastField.current.focus();
    else focusFirst();
  };
  const act = (action: "save" | "cancel") => {
    if (asking) {
      if (action === "cancel") keepEditing();
      return;
    }
    if (action === "save") {
      save();
    } else if (changed(title, body)) {
      lastField.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
      setAsking(true);
    } else {
      onCancel();
    }
  };
  const onKeyDown = (e: KeyboardEvent) => {
    const action = editorAction(e);
    if (action === null) return;
    // The editor owns these keys: the detail and the list behind it never see them.
    e.preventDefault();
    e.stopPropagation();
    act(action);
  };

  return (
    <div className="issue-editor" role="form" aria-label={label} onKeyDown={onKeyDown}>
      {bodyOnly === undefined && (
        <input
          ref={titleField}
          className="editor-title"
          type="text"
          aria-label="Title"
          placeholder="Issue title"
          value={title}
          onChange={(e) => setTitle(e.target.value)}
        />
      )}
      <MarkdownEditor
        editorRef={bodyField}
        label={bodyOnly?.label ?? "Description"}
        placeholder={bodyOnly?.placeholder ?? "Add description…"}
        value={body}
        onChange={setBody}
        onSubmit={() => act("save")}
        onCancel={() => act("cancel")}
        submitKey="editor.save"
        cancelKey="editor.cancel"
        minRows={12}
      />
      {extra}
      {shownProblem !== null && (
        <p className="problem" role="alert">
          {shownProblem}
        </p>
      )}
      {asking ? (
        <div className="editor-ask" role="alertdialog" aria-label={discardText}>
          <span>{discardText}</span>
          <span className="spacer" />
          <Tooltip label="Keep editing" keys={chips("editor.cancel")}>
            {(trigger) => (
              <button type="button" className="button tertiary" onClick={keepEditing} {...trigger}>
                Keep editing
              </button>
            )}
          </Tooltip>
          <Tooltip label="Discard" keys={chips("dialog.confirm")}>
            {(trigger) => (
              <button ref={discard} type="button" className="button secondary" onClick={onCancel} {...trigger}>
                Discard
              </button>
            )}
          </Tooltip>
        </div>
      ) : (
        <div className="editor-actions">
          {footer}
          <span className="spacer" />
          <Tooltip label="Cancel" keys={chips("editor.cancel")}>
            {(trigger) => (
              <button type="button" className="button tertiary" onClick={() => (changed(title, body) ? setAsking(true) : onCancel())} {...trigger}>
                Cancel
              </button>
            )}
          </Tooltip>
          <Tooltip label={saveText} keys={chips("editor.save")}>
            {(trigger) => (
              <button type="button" className="button primary" onClick={save} {...trigger}>
                {saveText}
              </button>
            )}
          </Tooltip>
        </div>
      )}
    </div>
  );
}
