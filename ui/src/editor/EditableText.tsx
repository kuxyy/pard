// A title and a description that become editable where they are read (the way Linear does it):
// the same type, the same left edge, no box. Reading is `<RichText>`; editing is
// `<MarkdownEditor variant="inline">`. One file so an issue and a pull request cannot drift apart.

import { type ReactNode, type Ref, type RefObject, useLayoutEffect, useRef, useState } from "react";

import { type KeyPress, pressed } from "../shortcuts/registry.ts";
import { chips } from "../shortcuts/registry.ts";
import { RichText } from "../screens/RichText.tsx";
import { Tooltip } from "../screens/Tooltip.tsx";
import { clickedSourceOffset } from "./click-position.ts";
import { MarkdownEditor, type MarkdownEditorHandle } from "./MarkdownEditor.tsx";

/** Where a click put the edit: a place in the description, or the title. */
export type EditAt = number | "title";

/** A click that is a request to edit: not on a link, a checkbox or a disclosure, nor ending a selection. */
function asksToEdit(target: EventTarget): boolean {
  if (target instanceof Element && target.closest("a, input, button, summary") !== null) return false;
  return (window.getSelection()?.toString() ?? "") === "";
}

/** The title: an `<h1>` until it is edited, then an input that looks the same. */
export function EditableTitle({
  value,
  editing,
  onChange,
  onEdit,
  onSubmit,
  onCancel,
  onNext,
  label,
  inputRef,
}: {
  value: string;
  editing: boolean;
  onChange: (title: string) => void;
  /** A click on the title; left out, the title is not editable. */
  onEdit?: () => void;
  onSubmit: () => void;
  onCancel: () => void;
  /** Enter: on to the description. */
  onNext: () => void;
  label: string;
  inputRef?: Ref<HTMLInputElement>;
}) {
  if (!editing) {
    return (
      <h1 className={onEdit === undefined ? "detail-title" : "detail-title editable"} onClick={onEdit}>
        {value}
      </h1>
    );
  }
  return (
    <input
      ref={inputRef}
      className="detail-title detail-title-input"
      type="text"
      aria-label={label}
      value={value}
      onChange={(e) => onChange(e.target.value)}
      onKeyDown={(e) => {
        const act = pressed(e, "editor.save") ? onSubmit : pressed(e, "editor.cancel") ? onCancel : pressed(e, "field.submit") ? onNext : null;
        if (act === null) return;
        e.preventDefault();
        e.stopPropagation();
        act();
      }}
    />
  );
}

/** The description: rich text until it is edited, then the editor in its place. */
export function EditableBody({
  value,
  editing,
  onChange,
  onEdit,
  onSubmit,
  onCancel,
  label,
  placeholder,
  empty,
  cursor,
  editorRef,
}: {
  value: string;
  editing: boolean;
  onChange: (body: string) => void;
  /** A click on the text, with the place of the source it was on; left out, it is not editable. */
  onEdit?: (at: number) => void;
  onSubmit: () => void;
  onCancel: () => void;
  label: string;
  placeholder: string;
  /** What stands in for an empty description. */
  empty: ReactNode;
  /** Where the cursor starts when the editor opens. */
  cursor?: number;
  editorRef?: Ref<MarkdownEditorHandle>;
}) {
  if (editing) {
    return (
      <MarkdownEditor
        variant="inline"
        editorRef={editorRef}
        label={label}
        placeholder={placeholder}
        value={value}
        onChange={onChange}
        onSubmit={onSubmit}
        onCancel={onCancel}
        submitKey="editor.save"
        cancelKey="editor.cancel"
        autoFocus={cursor !== undefined}
        initialCursor={cursor}
      />
    );
  }
  return (
    <div
      className={onEdit === undefined ? undefined : "description-editable"}
      aria-label="Description"
      // eslint-disable-next-line pard/keyboard-accessible -- `E` is the keyboard way into the same editor
      onClick={(e) => {
        if (onEdit === undefined || !asksToEdit(e.target)) return;
        onEdit(clickedSourceOffset(e.currentTarget, value, e));
      }}
    >
      {value.trim() === "" ? empty : <RichText>{value}</RichText>}
    </div>
  );
}

interface InPlace {
  title: string;
  body: string;
  setTitle: (title: string) => void;
  setBody: (body: string) => void;
  /** The question before dropping typed text is open. */
  asking: boolean;
  problem: string | null;
  save: () => void;
  /** Esc: leaves, asking first when it would drop text. */
  leave: () => void;
  keepEditing: () => void;
  discard: () => void;
  titleRef: RefObject<HTMLInputElement | null>;
  bodyRef: RefObject<MarkdownEditorHandle | null>;
}

/**
 * The state of text being edited in place: the title and description as typed, the discard
 * question, and the keys that move between them. While `editing` is false it holds nothing.
 */
export function useInPlaceText(opts: {
  editing: boolean;
  title: string;
  body: string;
  /** Why it cannot be saved yet; `null` when it can. */
  problem: (title: string, body: string) => string | null;
  changed: (title: string, body: string) => boolean;
  onSave: (title: string, body: string) => void;
  onCancel: () => void;
  /** Where the editor opened: the title (`null` for the key), or a place in the description. */
  at: EditAt | null;
}): InPlace {
  const { editing, at } = opts;
  const [draft, setDraft] = useState<{ title: string; body: string } | null>(null);
  if (editing && draft === null) setDraft({ title: opts.title, body: opts.body });
  if (!editing && draft !== null) setDraft(null);
  const title = draft?.title ?? opts.title;
  const body = draft?.body ?? opts.body;
  const [asking, setAsking] = useState(false);
  const [shown, setShown] = useState<string | null>(null);
  const titleRef = useRef<HTMLInputElement>(null);
  const bodyRef = useRef<MarkdownEditorHandle>(null);
  const was = useRef(false);

  useLayoutEffect(() => {
    if (editing && !was.current) {
      setAsking(false);
      setShown(null);
      // A click in the description opens the editor there; `E` and a click on the title start at the title.
      if (typeof at !== "number") {
        const field = titleRef.current;
        field?.focus();
        // `E` selects the title to retype it; a click leaves the caret at the end, as in any text.
        if (at === null) field?.select();
        else field?.setSelectionRange(field.value.length, field.value.length);
      }
    }
    was.current = editing;
  }, [editing, at]);

  const save = () => {
    const why = opts.problem(title, body);
    setShown(why);
    if (why === null) opts.onSave(title, body);
    else titleRef.current?.focus();
  };
  // Where the typing was when the question opened, to go back to it.
  const lastField = useRef<HTMLElement | null>(null);
  const keepEditing = () => {
    setAsking(false);
    lastField.current?.focus();
  };
  const leave = () => {
    if (asking) keepEditing();
    else if (opts.changed(title, body)) {
      lastField.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
      setAsking(true);
    } else opts.onCancel();
  };
  return {
    title,
    body,
    setTitle: (t) => setDraft({ title: t, body }),
    setBody: (b) => setDraft({ title, body: b }),
    asking,
    problem: shown,
    save,
    leave,
    keepEditing,
    discard: opts.onCancel,
    titleRef,
    bodyRef,
  };
}

/** The Save and Cancel row under text edited in place, or the question before it is dropped. */
export function EditBar({ edit, saveText, discardText }: { edit: InPlace; saveText: string; discardText: string }) {
  const discard = useRef<HTMLButtonElement>(null);
  useLayoutEffect(() => {
    if (edit.asking) discard.current?.focus();
  }, [edit.asking]);
  return (
    <>
      {edit.problem !== null && (
        <p className="problem" role="alert">
          {edit.problem}
        </p>
      )}
      {edit.asking ? (
        <div
          className="editor-ask"
          role="alertdialog"
          aria-label={discardText}
          onKeyDown={(e: KeyPress & { preventDefault: () => void; stopPropagation: () => void }) => {
            if (!pressed(e, "editor.cancel")) return;
            e.preventDefault();
            e.stopPropagation();
            edit.keepEditing();
          }}
        >
          <span>{discardText}</span>
          <span className="spacer" />
          <Tooltip label="Keep editing" keys={chips("editor.cancel")}>
            {(trigger) => (
              <button type="button" className="button tertiary" onClick={edit.keepEditing} {...trigger}>
                Keep editing
              </button>
            )}
          </Tooltip>
          <Tooltip label="Discard" keys={chips("dialog.confirm")}>
            {(trigger) => (
              <button ref={discard} type="button" className="button secondary" onClick={edit.discard} {...trigger}>
                Discard
              </button>
            )}
          </Tooltip>
        </div>
      ) : (
        <div className="editor-actions in-place-actions">
          <span className="spacer" />
          <Tooltip label="Cancel" keys={chips("editor.cancel")}>
            {(trigger) => (
              <button type="button" className="button tertiary" onClick={edit.leave} {...trigger}>
                Cancel
              </button>
            )}
          </Tooltip>
          <Tooltip label={saveText} keys={chips("editor.save")}>
            {(trigger) => (
              <button type="button" className="button tertiary" onClick={edit.save} {...trigger}>
                {saveText}
              </button>
            )}
          </Tooltip>
        </div>
      )}
    </>
  );
}
