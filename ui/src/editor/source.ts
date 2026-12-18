// The Markdown source is the document (ADR-0007): the editor holds exactly the text it was
// given and hands it back unchanged, so opening and saving never rewrites a byte.

import { EditorState, type Extension } from "@codemirror/state";

/**
 * Open `text`. Lines are split only on the one line break the text uses, so a CRLF body comes
 * back with CRLF and a lone `\r` is never turned into `\n`.
 */
export function openMarkdown(text: string, extensions: Extension = []): EditorState {
  const lineBreak = text.includes("\r\n") ? "\r\n" : "\n";
  return EditorState.create({ doc: text, extensions: [EditorState.lineSeparator.of(lineBreak), extensions] });
}

/** The Markdown of the editor, with the line breaks it was opened with. */
export function readMarkdown(state: EditorState): string {
  return state.sliceDoc();
}

/** The state after replacing `from..to` with `insert`; for tests and callers without a view. */
export function replaceRange(state: EditorState, from: number, to: number, insert: string): EditorState {
  return state.update({ changes: { from, to, insert } }).state;
}
