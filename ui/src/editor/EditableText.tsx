// A title and a description that become editable where they are read (the way Linear does it):
// the same type, the same left edge, no box. Reading is `<RichText>`; editing is
// `<MarkdownEditor variant="inline">`. One file so an issue and a pull request cannot drift apart.

import {
  type FocusEvent,
  type ReactNode,
  type Ref,
  type RefObject,
  useLayoutEffect,
  useRef,
  useState,
} from "react";

import { type KeyPress, pressed } from "../shortcuts/registry.ts";
import { chips } from "../shortcuts/registry.ts";
import { problemText } from "../ipc/use-event.ts";
import { isTyping } from "../shortcuts/go.ts";
import { leaveGuards } from "../screens/leave-guard.ts";
import { RichText } from "../screens/RichText.tsx";
import { Tooltip } from "../screens/Tooltip.tsx";
import { clickedSourceOffset } from "./click-position.ts";
import { MarkdownEditor, type MarkdownEditorHandle } from "./MarkdownEditor.tsx";
import { record, redo, startHistory, type TextHistory, undo } from "./text-history.ts";

/** Where a click put the edit: a place in the description, or the title. */
export type EditAt = number | "title";

/** A click that is a request to edit: not on a link, a checkbox or a disclosure, nor ending a selection. */
function asksToEdit(target: EventTarget): boolean {
  if (target instanceof Element && target.closest("a, input, button, summary") !== null) return false;
  return (window.getSelection()?.toString() ?? "") === "";
}

/** The parts of the editor: the focus may move among them without closing it. */
const EDITOR_PARTS = ".detail-title-input, .md-editor-inline, .edit-bar";

let pointerHeld = false;
if (typeof window !== "undefined") {
  window.addEventListener("pointerdown", () => (pointerHeld = true), true);
  window.addEventListener("pointerup", () => (pointerHeld = false), true);
  window.addEventListener("pointercancel", () => (pointerHeld = false), true);
}

/** Runs `then` once a held pointer is up and its click delivered: closing moves what is under it. */
function afterClick(then: () => void) {
  if (pointerHeld) window.addEventListener("pointerup", () => setTimeout(then), { once: true, capture: true });
  else setTimeout(then);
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
  onUndo,
  onRedo,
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
  onUndo: () => void;
  onRedo: () => void;
  label: string;
  inputRef?: Ref<HTMLInputElement>;
}) {
  if (!editing) {
    return (
      <h1 className={onEdit === undefined ? "detail-title" : "detail-title editable"}>
        {/* Only the text takes the click, not the rest of its line. */}
        {/* eslint-disable-next-line pard/keyboard-accessible -- `E` is the keyboard way into the same editor */}
        <span onClick={onEdit}>{value}</span>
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
        const act = pressed(e, "editor.save")
          ? onSubmit
          : pressed(e, "editor.cancel")
            ? onCancel
            : pressed(e, "field.submit")
              ? onNext
              : pressed(e, "editor.undo")
                ? onUndo
                : pressed(e, "editor.redo")
                  ? onRedo
                  : null;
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
  undoTitle: () => void;
  redoTitle: () => void;
  /** Whether what is typed differs from what was there. */
  dirty: boolean;
  /** The question before dropping typed text is open. */
  asking: boolean;
  problem: string | null;
  save: () => void;
  /** Esc: leaves, asking first when it would drop text. */
  leave: () => void;
  keepEditing: () => void;
  discard: () => void;
  /** `E` while the editor is open: back to the title. */
  focusTitle: () => void;
  /** Spread on the element around the text and its bar. */
  focusProps: { onFocus: (e: FocusEvent) => void; onBlur: (e: FocusEvent) => void };
  titleRef: RefObject<HTMLInputElement | null>;
  bodyRef: RefObject<MarkdownEditorHandle | null>;
}

interface Draft {
  title: TextHistory;
  body: string;
}

/**
 * The state of text being edited in place: the title and description as typed, the discard
 * question, the undo history and the ways out. While `editing` is false it holds nothing.
 */
export function useInPlaceText(opts: {
  editing: boolean;
  title: string;
  body: string;
  /** Why it cannot be saved yet; `null` when it can. */
  problem: (title: string, body: string) => string | null;
  changed: (title: string, body: string) => boolean;
  /** A promise keeps the editor open until it resolves; if it rejects, the text stays with why. */
  onSave: (title: string, body: string) => unknown;
  onCancel: () => void;
  /** Where the editor opened: the title (`null` for the key), or a place in the description. */
  at: EditAt | null;
}): InPlace {
  const { editing, at } = opts;
  const fresh = (): Draft => ({ title: startHistory(opts.title), body: opts.body });
  const [draft, setDraft] = useState<Draft | null>(null);
  if (editing && draft === null) setDraft(fresh());
  const title = draft?.title.present ?? opts.title;
  const body = draft?.body ?? opts.body;
  const dirty = editing && opts.changed(title, body);
  const [asking, setAsking] = useState(false);
  const [shown, setShown] = useState<string | null>(null);
  // Closed, it forgets everything: a question left open would take the focus of the next editor.
  if (!editing && draft !== null) {
    setDraft(null);
    setAsking(false);
    setShown(null);
  }
  const titleRef = useRef<HTMLInputElement>(null);
  const bodyRef = useRef<MarkdownEditorHandle>(null);
  const was = useRef(false);
  // Saved or dropped, even before the next render: nothing is left to lose.
  const closed = useRef(false);
  // A save is out and not answered yet.
  const saving = useRef(false);
  // The way out that opened the question.
  const pending = useRef<(() => void) | null>(null);
  // Where the typing was, to go back to it.
  const lastField = useRef<HTMLElement | null>(null);

  // Bumped to put the caret at the end of the title, once it shows the new text.
  const [titleCaret, setTitleCaret] = useState(0);
  const focusTitle = () => setTitleCaret((n) => n + 1);
  useLayoutEffect(() => {
    const field = titleRef.current;
    if (titleCaret === 0 || field === null) return;
    field.focus();
    field.setSelectionRange(field.value.length, field.value.length);
  }, [titleCaret]);

  useLayoutEffect(() => {
    if (editing && !was.current) {
      closed.current = false;
      saving.current = false;
      pending.current = null;
      lastField.current = null;
      // A click in the description opens the editor there; `E` and a click on the title start at the title.
      if (typeof at !== "number") {
        const field = titleRef.current;
        field?.focus();
        field?.setSelectionRange(field.value.length, field.value.length);
      }
    }
    was.current = editing;
  }, [editing, at]);

  const change = (edit: (d: Draft) => Draft) => setDraft((d) => edit(d ?? fresh()));
  const undoTitle = () => {
    change((d) => ({ ...d, title: undo(d.title) }));
    focusTitle();
  };
  const redoTitle = () => {
    change((d) => ({ ...d, title: redo(d.title) }));
    focusTitle();
  };

  const takePending = () => {
    const go = pending.current;
    pending.current = null;
    return go;
  };
  const close = () => {
    if (closed.current) return;
    closed.current = true;
    opts.onCancel();
  };
  const discard = () => {
    const go = takePending();
    close();
    go?.();
  };
  const save = () => {
    if (saving.current) return;
    const why = opts.problem(title, body);
    setShown(why);
    setAsking(false);
    const go = takePending();
    if (why !== null) {
      titleRef.current?.focus();
      return;
    }
    const sent = opts.onSave(title, body);
    if (!(sent instanceof Promise)) {
      closed.current = true;
      go?.();
      return;
    }
    saving.current = true;
    sent.then(
      () => {
        saving.current = false;
        // Discarded while it was out: the way out went with that.
        if (closed.current) return;
        close();
        go?.();
      },
      (e: unknown) => {
        saving.current = false;
        setShown(problemText(e));
        const field = lastField.current;
        if (field?.isConnected) field.focus();
        else titleRef.current?.focus();
      },
    );
  };
  const keepEditing = () => {
    pending.current = null;
    setAsking(false);
    const field = lastField.current;
    if (field?.isConnected) field.focus();
    else titleRef.current?.focus();
  };
  const leave = () => {
    if (asking) keepEditing();
    else if (opts.changed(title, body)) setAsking(true);
    else close();
  };

  // What the guard, the window's keys and a late blur read: the latest render.
  const live = useRef({ dirty, close, draft });
  useLayoutEffect(() => {
    live.current = { dirty, close, draft };
  });
  useLayoutEffect(() => {
    if (!editing) return;
    return leaveGuards.register({
      dirty: () => !closed.current && live.current.dirty,
      ask: (go) => {
        pending.current = go;
        setAsking(true);
      },
      close: () => live.current.close(),
    });
  }, [editing]);

  // With the focus in no field, `E` goes back to the title and `Ctrl+Z` to what was typed last.
  useLayoutEffect(() => {
    if (!editing) return;
    const onKey = (e: KeyboardEvent) => {
      if (isTyping(e.target)) return;
      const target = e.target instanceof Element ? e.target : null;
      // A menu or a dialog keeps its keys; the question in the bar is part of the editor.
      if (target?.closest('[role="dialog"], [role="menu"], [role="listbox"], [role="alertdialog"]:not(.editor-ask)')) return;
      if (pressed(e, "detail.edit", "pr.edit")) {
        e.preventDefault();
        focusTitle();
      } else if (pressed(e, "detail.undoEdit") && !e.defaultPrevented) {
        e.preventDefault();
        setAsking(false);
        pending.current = null;
        if ((live.current.draft?.title.past.length ?? 0) > 0) undoTitle();
        else bodyRef.current?.undo();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  const focusProps = {
    onFocus: (e: FocusEvent) => {
      if (e.target instanceof HTMLElement && e.target.closest(".detail-title-input, .md-editor-inline")) {
        lastField.current = e.target;
      }
    },
    // With nothing changed, a click elsewhere closes the editor.
    onBlur: (e: FocusEvent) => {
      const from = e.target;
      if (!editing || !from.closest(EDITOR_PARTS)) return;
      afterClick(() => {
        const now = document.activeElement;
        // Still the same element: the window lost the focus, not the editor.
        if (now === from || now?.closest(EDITOR_PARTS)) return;
        if (!live.current.dirty) live.current.close();
      });
    },
  };

  return {
    title,
    body,
    setTitle: (t) => change((d) => ({ ...d, title: record(d.title, t) })),
    setBody: (b) => change((d) => ({ ...d, body: b })),
    undoTitle,
    redoTitle,
    dirty,
    asking,
    problem: shown,
    save,
    leave,
    keepEditing,
    discard,
    focusTitle,
    focusProps,
    titleRef,
    bodyRef,
  };
}

/**
 * Save and Cancel while text is edited, or the question before it is dropped. It takes no room: a
 * holder of no height where it is put, with the surface floating at its right end.
 */
export function EditBar({ edit, saveText, discardText }: { edit: InPlace; saveText: string; discardText: string }) {
  const discard = useRef<HTMLButtonElement>(null);
  useLayoutEffect(() => {
    if (edit.asking) discard.current?.focus();
  }, [edit.asking]);
  return (
    <div className="edit-bar">
      <div
        className="edit-bar-surface"
        // A press on the surface itself leaves the focus in the text.
        onMouseDown={(e) => {
          if (!(e.target instanceof Element && e.target.closest("button"))) e.preventDefault();
        }}
      >
        {edit.problem !== null && (
          <p className="problem" role="alert">
            {edit.problem}
          </p>
        )}
        {edit.asking ? (
          <div
            key="ask"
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
            <span className="edit-bar-buttons">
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
              <Tooltip label={saveText} keys={chips("editor.save")}>
                {(trigger) => (
                  <button type="button" className="button primary" onClick={edit.save} {...trigger}>
                    {saveText}
                  </button>
                )}
              </Tooltip>
            </span>
          </div>
        ) : (
          <div key="actions" className="editor-actions">
            <span className="secondary" role="status">
              {edit.dirty ? "Unsaved changes" : "Editing"}
            </span>
            <span className="edit-bar-buttons">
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
            </span>
          </div>
        )}
      </div>
    </div>
  );
}
