// Live preview, the Obsidian way: the Markdown source is the document, and decorations dress it.
// Away from the cursor the marks (`**`, `#`, `[](…)`) are hidden; on it they show, so what is
// typed is always what is saved. Nothing here changes the text.

import { syntaxTree } from "@codemirror/language";
import { type EditorState, type Extension, type Range } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView, ViewPlugin, type ViewUpdate, WidgetType } from "@codemirror/view";
import type { SyntaxNode } from "@lezer/common";

import { toggleTask } from "./commands.ts";

const hidden = Decoration.replace({});
const line = (cls: string, hang?: number) =>
  Decoration.line({ class: cls, ...(hang === undefined ? {} : { attributes: { style: `--hang: ${hang}ch` } }) });

/** The checkbox of a task list item; clicking it flips `[ ]` and `[x]` in the source. */
class TaskBox extends WidgetType {
  readonly checked: boolean;
  constructor(checked: boolean) {
    super();
    this.checked = checked;
  }
  override eq(other: TaskBox): boolean {
    return other.checked === this.checked;
  }
  override toDOM(): HTMLElement {
    const box = document.createElement("input");
    box.type = "checkbox";
    box.className = "checkbox md-task-box";
    box.checked = this.checked;
    box.tabIndex = -1;
    box.setAttribute("aria-label", this.checked ? "Done" : "Not done");
    return box;
  }
  override ignoreEvent(): boolean {
    return false;
  }
}

/** A bullet list's marker (`-`, `*`, `+`) away from the cursor: a dot drawn by CSS, not a font glyph. */
class Bullet extends WidgetType {
  override eq(): boolean {
    return true;
  }
  override toDOM(): HTMLElement {
    const dot = document.createElement("span");
    dot.className = "md-bullet";
    dot.setAttribute("aria-hidden", "true");
    return dot;
  }
}

/** The decorations of `state` over `ranges`, with the marks of the text the cursor is in showing. */
export function previewDecorations(state: EditorState, ranges: readonly { from: number; to: number }[]): DecorationSet {
  const found: Range<Decoration>[] = [];
  const { doc, selection } = state;
  const touches = (from: number, to: number) => selection.ranges.some((r) => r.from <= to && r.to >= from);
  const cursorLines = new Set<number>();
  for (const r of selection.ranges) {
    for (let n = doc.lineAt(r.from).number; n <= doc.lineAt(r.to).number; n++) cursorLines.add(n);
  }
  const onCursorLine = (pos: number) => cursorLines.has(doc.lineAt(pos).number);
  const hide = (from: number, to: number) => {
    if (to > from && !doc.sliceString(from, to).includes("\n")) found.push(hidden.range(from, to));
  };
  const mark = (from: number, to: number, cls: string) => {
    if (to > from) found.push(Decoration.mark({ class: cls }).range(from, to));
  };
  /** Each line of a block, from the first the viewport shows to the last it shows. */
  const lines = (node: SyntaxNode, vp: { from: number; to: number }, each: (from: number, index: number, count: number) => Decoration) => {
    const first = doc.lineAt(node.from).number;
    const last = doc.lineAt(Math.max(node.from, node.to - 1)).number;
    const from = Math.max(first, doc.lineAt(vp.from).number);
    const to = Math.min(last, doc.lineAt(Math.min(vp.to, doc.length)).number);
    for (let n = from; n <= to; n++) {
      const l = doc.line(n);
      found.push(each(l.from, n - first, last - first + 1).range(l.from));
    }
  };

  for (const vp of ranges) {
    syntaxTree(state).iterate({
      from: vp.from,
      to: vp.to,
      enter(ref) {
        const node = ref.node;
        const name = ref.name;
        if (/^ATXHeading[1-6]$/.test(name) || /^SetextHeading[12]$/.test(name)) {
          const level = Math.min(3, Number(name.slice(-1)));
          lines(node, vp, () => line(`md-h md-h${level}`));
        } else if (name === "HeaderMark" && node.parent?.name.startsWith("ATX") === true) {
          if (!onCursorLine(node.from)) hide(node.from, Math.min(doc.lineAt(node.from).to, node.to + 1));
          else mark(node.from, node.to, "md-mark");
        } else if (name === "StrongEmphasis") {
          mark(node.from, node.to, "md-strong");
        } else if (name === "Emphasis") {
          mark(node.from, node.to, "md-em");
        } else if (name === "Strikethrough") {
          mark(node.from, node.to, "md-strike");
        } else if (name === "InlineCode") {
          mark(node.from, node.to, "code md-code");
        } else if (name === "EmphasisMark" || name === "StrikethroughMark" || name === "CodeMark") {
          if (name === "CodeMark" && node.parent?.name === "FencedCode") {
            mark(node.from, node.to, "md-fence");
          } else if (touches(node.parent?.from ?? node.from, node.parent?.to ?? node.to)) {
            mark(node.from, node.to, "md-mark");
          } else {
            hide(node.from, node.to);
          }
        } else if (name === "Link") {
          const marks: SyntaxNode[] = [];
          for (let c = node.firstChild; c; c = c.nextSibling) if (c.name === "LinkMark") marks.push(c);
          const open = marks[0];
          const close = marks[1];
          if (open === undefined || close === undefined) return;
          mark(open.to, close.from, "md-link");
          if (touches(node.from, node.to)) {
            mark(node.from, open.to, "md-mark");
            mark(close.from, node.to, "md-mark");
          } else {
            hide(node.from, open.to);
            hide(close.from, node.to);
          }
        } else if (name === "URL" && node.parent?.name !== "Link" && node.parent?.name !== "Image") {
          mark(node.from, node.to, "md-link");
        } else if (name === "FencedCode" || name === "CodeBlock") {
          lines(node, vp, (_from, i, count) =>
            line(`code-block md-codeblock${i === 0 ? " md-codeblock-first" : ""}${i === count - 1 ? " md-codeblock-last" : ""}`),
          );
        } else if (name === "Blockquote") {
          lines(node, vp, () => line("md-quote"));
        } else if (name === "QuoteMark") {
          if (onCursorLine(node.from)) mark(node.from, node.to, "md-mark");
          else hide(node.from, Math.min(doc.lineAt(node.from).to, node.to + (doc.sliceString(node.to, node.to + 1) === " " ? 1 : 0)));
        } else if (name === "HorizontalRule") {
          lines(node, vp, () => line(onCursorLine(node.from) ? "md-hr md-hr-active" : "md-hr"));
        } else if (name === "ListItem") {
          const listMark = node.getChild("ListMark");
          if (listMark === null) return;
          const l = doc.lineAt(node.from);
          if (l.number >= doc.lineAt(vp.from).number) found.push(line("md-li", listMark.to + 1 - l.from).range(l.from));
        } else if (name === "ListMark") {
          const task = node.nextSibling?.name === "Task" ? node.nextSibling.getChild("TaskMarker") : null;
          if (onCursorLine(node.from) || node.parent?.parent?.name === "OrderedList") {
            mark(node.from, node.to, "md-list-mark");
          } else if (task !== null && task !== undefined) {
            // A task shows only its checkbox.
            hide(node.from, task.from);
          } else {
            found.push(Decoration.replace({ widget: new Bullet() }).range(node.from, node.to));
          }
        } else if (name === "TaskMarker") {
          if (onCursorLine(node.from) || touches(node.from, node.to)) {
            mark(node.from, node.to, "md-mark");
          } else {
            const checked = doc.sliceString(node.from + 1, node.from + 2) !== " ";
            found.push(Decoration.replace({ widget: new TaskBox(checked) }).range(node.from, node.to));
          }
        } else if (name === "HTMLBlock" || name === "CommentBlock" || name === "ProcessingInstructionBlock") {
          lines(node, vp, () => line("md-html"));
        } else if (name === "HTMLTag" || name === "Comment" || name === "ProcessingInstruction") {
          mark(node.from, node.to, "md-html-inline");
        } else if (name === "TableDelimiter") {
          mark(node.from, node.to, "md-mark");
        }
      },
    });
  }
  return Decoration.set(found, true);
}

const plugin = ViewPlugin.fromClass(
  class {
    decorations: DecorationSet;
    constructor(view: EditorView) {
      this.decorations = previewDecorations(view.state, view.visibleRanges);
    }
    update(u: ViewUpdate) {
      if (u.docChanged || u.selectionSet || u.viewportChanged || syntaxTree(u.startState) !== syntaxTree(u.state)) {
        this.decorations = previewDecorations(u.state, u.view.visibleRanges);
      }
    }
  },
  { decorations: (p) => p.decorations },
);

/** Clicking a task's checkbox flips the source. */
const taskClicks = EditorView.domEventHandlers({
  mousedown(e, view) {
    const target = e.target;
    if (!(target instanceof HTMLElement) || !target.classList.contains("md-task-box")) return false;
    e.preventDefault();
    const spec = toggleTask(view.state, view.posAtDOM(target));
    if (spec !== null) view.dispatch(spec);
    return true;
  },
});

export const livePreview: Extension = [plugin, taskClicks];
