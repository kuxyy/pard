import { defaultKeymap, history, historyKeymap, undo } from "@codemirror/commands";
import { type EditorState, type Extension, Prec, Transaction } from "@codemirror/state";
import { EditorView, keymap, placeholder as placeholderText, type ViewUpdate } from "@codemirror/view";
import { type CSSProperties, type Ref, useEffect, useImperativeHandle, useLayoutEffect, useRef } from "react";

import { pressed, type ShortcutId } from "../shortcuts/registry.ts";
import "./MarkdownEditor.css";
import { continueMarkup, indentItems, insertLink, outdentItems, pasteLink, wrapSelection, type Target } from "./commands.ts";
import { codeHighlighting, markdownLanguageSupport } from "./language.ts";
import { livePreview } from "./preview.ts";
import { openMarkdown, readMarkdown } from "./source.ts";

export interface MarkdownEditorHandle {
  /** Focus the editor, the cursor at `position` (a place in the text, or its `"end"`). */
  focus: (position?: number | "end") => void;
  /** Focus it and take its last change back. */
  undo: () => void;
}

interface Props {
  value: string;
  onChange: (value: string) => void;
  /** Ctrl/Cmd+Enter. Left out, the key goes on to the page. */
  onSubmit?: () => void;
  /** Esc. Left out, the key goes on to the page. */
  onCancel?: () => void;
  placeholder?: string;
  autoFocus?: boolean;
  /** Where the cursor starts when `autoFocus` is set; the end of the text by default. */
  initialCursor?: number | "end";
  /** Lines the editor is at least tall; the `comment` variant starts at one. */
  minRows?: number;
  /** The lines a `comment` grows to before it scrolls inside. */
  maxRows?: number;
  /**
   * `body`: a field of its own (release notes). `comment`: inside a card, one line at rest.
   * `inline`: text edited where it is read: no border, background or padding, as tall as its text.
   */
  variant?: "body" | "comment" | "inline";
  /** What a screen reader calls it. */
  label: string;
  /** The ids of the shortcuts that submit and cancel; a review's differ from a comment's. */
  submitKey?: ShortcutId;
  cancelKey?: ShortcutId;
  /** `aria-keyshortcuts`, for a box a shortcut focuses. */
  keyShortcuts?: string;
  /** Focus hints of the box (`useFocusHints`). */
  hints?: { onFocus: () => void; onBlur: () => void };
  editorRef?: Ref<MarkdownEditorHandle>;
  className?: string;
}

/**
 * The one place the user writes Markdown (ADR-0007): the source is the text, drawn as it will be
 * read as soon as the cursor leaves it. Typed in a CodeMirror 6 view; `value` and `onChange` carry
 * exactly the source, byte for byte.
 */
export function MarkdownEditor({
  value,
  onChange,
  onSubmit,
  onCancel,
  placeholder,
  autoFocus = false,
  initialCursor = "end",
  minRows,
  maxRows = 12,
  variant = "body",
  label,
  submitKey = "box.post",
  cancelKey = "box.leave",
  keyShortcuts,
  hints,
  editorRef,
  className,
}: Props) {
  const host = useRef<HTMLDivElement>(null);
  const view = useRef<EditorView | null>(null);
  // The latest props, read by the view's handlers, which are made once.
  const live = useRef({ onChange, onSubmit, onCancel, submitKey, cancelKey, hints });
  useEffect(() => {
    live.current = { onChange, onSubmit, onCancel, submitKey, cancelKey, hints };
  });
  const extension = useRef<Extension>([]);
  const stateFor = (text: string): EditorState => openMarkdown(text, extension.current);

  useLayoutEffect(() => {
    extension.current = buildExtensions({ placeholder, label, keyShortcuts }, live);
    const editor = new EditorView({ state: stateFor(value), parent: host.current ?? undefined });
    view.current = editor;
    if (autoFocus) {
      const at = initialCursor === "end" ? editor.state.doc.length : Math.min(initialCursor, editor.state.doc.length);
      editor.dispatch({ selection: { anchor: at } });
      editor.focus();
    }
    return () => {
      editor.destroy();
      view.current = null;
    };
    // The view is made once; later props reach it through `live` and the effect below.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // A text set from outside (a draft coming back, a box cleared by a post) replaces the document.
  useEffect(() => {
    const editor = view.current;
    if (editor === null || value === readMarkdown(editor.state)) return;
    if (value.includes("\r\n") === (editor.state.lineBreak === "\r\n")) {
      // Same line breaks: replace the text in place, which is cheaper than a new state.
      editor.dispatch({
        changes: { from: 0, to: editor.state.doc.length, insert: value },
        selection: { anchor: value.length - (value.match(/\r\n/g)?.length ?? 0) },
        annotations: Transaction.addToHistory.of(false),
      });
    } else {
      editor.setState(stateFor(value));
      editor.dispatch({ selection: { anchor: editor.state.doc.length } });
    }
  }, [value]);

  useImperativeHandle(editorRef, () => ({
    focus(position = "end") {
      const editor = view.current;
      if (editor === null) return;
      const at = position === "end" ? editor.state.doc.length : Math.min(position, editor.state.doc.length);
      editor.dispatch({ selection: { anchor: at }, scrollIntoView: true });
      editor.focus();
    },
    undo() {
      const editor = view.current;
      if (editor === null) return;
      editor.focus();
      undo(editor);
    },
  }));

  const rows = minRows ?? (variant === "body" ? 8 : 1);
  const style = { "--md-rows": rows, "--md-max-rows": maxRows } as CSSProperties;
  return <div ref={host} className={`md-editor md-editor-${variant}${className === undefined ? "" : ` ${className}`}`} style={style} />;
}

function buildExtensions(
  text: { placeholder: string | undefined; label: string; keyShortcuts: string | undefined },
  live: { current: { onChange: (v: string) => void; onSubmit?: () => void; onCancel?: () => void; submitKey: ShortcutId; cancelKey: ShortcutId; hints?: { onFocus: () => void; onBlur: () => void } } },
): Extension {
  const keys: [ShortcutId, (target: Target) => boolean][] = [
    ["editor.newline", continueMarkup],
    ["editor.indent", indentItems],
    ["editor.outdent", outdentItems],
    ["editor.bold", (t) => wrapSelection(t, "**")],
    ["editor.italic", (t) => wrapSelection(t, "*")],
    ["editor.code", (t) => wrapSelection(t, "`")],
    ["editor.link", insertLink],
  ];
  return [
    history(),
    keymap.of([...defaultKeymap, ...historyKeymap]),
    EditorView.lineWrapping,
    markdownLanguageSupport(),
    codeHighlighting,
    livePreview,
    ...(text.placeholder === undefined ? [] : [placeholderText(text.placeholder)]),
    EditorView.contentAttributes.of({
      role: "textbox",
      "aria-multiline": "true",
      "aria-label": text.label,
      ...(text.keyShortcuts === undefined ? {} : { "aria-keyshortcuts": text.keyShortcuts }),
    }),
    EditorView.updateListener.of((u: ViewUpdate) => {
      if (u.docChanged) live.current.onChange(readMarkdown(u.state));
    }),
    // Before CodeMirror's own keys: the page's submit and cancel, then what typing Markdown does.
    Prec.highest(
      EditorView.domEventHandlers({
        keydown(e, view) {
          if (view.composing) return false;
          const { onSubmit, onCancel, submitKey, cancelKey } = live.current;
          const handled = (run: () => boolean) => {
            if (!run()) return false;
            e.preventDefault();
            e.stopPropagation();
            return true;
          };
          if (onSubmit !== undefined && pressed(e, submitKey)) return handled(() => (onSubmit(), true));
          if (onCancel !== undefined && pressed(e, cancelKey)) return handled(() => (onCancel(), true));
          for (const [id, run] of keys) if (pressed(e, id)) return handled(() => run(view));
          return false;
        },
        paste(e, view) {
          const pasted = e.clipboardData?.getData("text/plain") ?? "";
          const spec = pasteLink(view.state, pasted);
          if (spec === null) return false;
          e.preventDefault();
          view.dispatch(spec);
          return true;
        },
        focus() {
          live.current.hints?.onFocus();
          return false;
        },
        blur() {
          live.current.hints?.onBlur();
          return false;
        },
      }),
    ),
  ];
}
