// Every keyboard shortcut of pard, and the only code that reads a key press (docs/design.md ›
// Shortcuts). Screens name a shortcut by its id: `pressed(e, "list.status")` to act on it,
// `chips("list.status")` to show it. ESLint `pard/shortcuts-module` keeps it that way.

/** The parts of a key press the registry reads. */
export interface KeyPress {
  key: string;
  ctrlKey: boolean;
  metaKey: boolean;
  altKey: boolean;
  shiftKey?: boolean;
}

interface Chord {
  /** `KeyboardEvent.key`; a letter matches in either case. */
  key: string;
  /** `Ctrl` or `Cmd` must be held; without it neither may be. `Alt` never may. */
  mod?: boolean;
  /** Whether `Shift` must be held. Left out, it does not matter. */
  shift?: boolean;
}

interface Binding {
  chords: readonly Chord[];
  /** The key chips that show it; `Mod` becomes `⌘` or `Ctrl`. */
  chips: readonly string[];
}

/** One chord, shown as `chips`. */
function key(name: string, chips: string, extra: Omit<Chord, "key"> = {}): Binding {
  return { chords: [{ key: name, ...extra }], chips: chips.split(" ") };
}

/** Several chords for the same shortcut, shown as `chips`. */
function any(chips: string, ...chords: Chord[]): Binding {
  return { chords, chips: chips.split(" ") };
}

const plain = { shift: false } as const;
const shifted = { shift: true } as const;
const mod = { mod: true } as const;

/** The id's prefix is its scope: two shortcuts of one scope never share a chord. */
export const SHORTCUTS = {
  "app.commands": key("k", "Mod K", { mod: true, shift: false }),
  "app.sync": key("r", "Mod R", { mod: true, shift: false }),
  "app.sources": key(",", "Mod ,", mod),

  "go.prefix": key("g", "G"),
  "go.issues": key("i", "G I"),
  "go.list": key("l", "G L"),
  "go.board": key("b", "G B"),
  "go.timeline": key("t", "G T"),
  "go.split": key("d", "G D"),
  "go.prs": key("p", "G P"),
  "go.releases": key("r", "G R"),
  "go.actions": key("a", "G A"),
  "go.sources": key("s", "G S"),
  "go.inbox": key("n", "G N"),
  "go.views": key("v", "G V"),

  "list.down": any("J", { key: "j", ...plain }, { key: "ArrowDown", ...plain }),
  "list.up": any("K", { key: "k", ...plain }, { key: "ArrowUp", ...plain }),
  "list.selectDown": any("Shift J", { key: "j", ...shifted }, { key: "ArrowDown", ...shifted }),
  "list.selectUp": any("Shift K", { key: "k", ...shifted }, { key: "ArrowUp", ...shifted }),
  "list.left": key("ArrowLeft", "←", plain),
  "list.right": key("ArrowRight", "→", plain),
  "list.moveLeft": any("[", { key: "ArrowLeft", ...shifted }, { key: "[" }),
  "list.moveRight": any("]", { key: "ArrowRight", ...shifted }, { key: "]" }),
  "list.toggleSelect": key("x", "X"),
  "list.clearSelection": key("Escape", "Esc"),
  "list.selectAll": key("a", "Mod A", { mod: true, shift: false }),
  "list.open": key("Enter", "Enter"),
  "list.search": key("/", "/"),
  "list.status": key("s", "S"),
  "list.priority": key("p", "P"),
  "list.milestone": key("m", "M", plain),
  // The estimate is GitHub's Effort field. By the Shift key, as `E` edits the text.
  "list.estimate": key("e", "Shift E", shifted),
  "list.labels": key("l", "L"),
  "list.assignees": key("a", "A"),
  "list.edit": key("e", "E", plain),
  // By the Shift key, not the letter's case: Caps Lock must not close an issue.
  "list.create": key("c", "C", plain),
  "list.toggleState": key("c", "Shift C", shifted),
  "list.discard": key("Delete", "Delete"),
  // The row's context menu, as the system opens one.
  "list.menu": any("Shift F10", { key: "F10", ...shifted }, { key: "ContextMenu" }),

  "detail.back": key("Escape", "Esc"),
  "detail.next": key("j", "J"),
  "detail.previous": key("k", "K"),
  "detail.status": key("s", "S"),
  "detail.priority": key("p", "P"),
  "detail.milestone": key("m", "M", plain),
  "detail.estimate": key("e", "Shift E", shifted),
  "detail.labels": key("l", "L"),
  "detail.assignees": key("a", "A"),
  "detail.edit": key("e", "E", plain),
  "detail.create": key("c", "C", plain),
  "detail.toggleState": key("c", "Shift C", shifted),
  // R for reply: C is the PRD's create.
  "detail.comment": key("r", "R"),
  // The last saved edit of the title and description, put back.
  "detail.undoEdit": key("z", "Mod Z", { mod: true, shift: false }),
  "detail.reopen": key("Enter", "Enter"),
  "detail.discard": key("Delete", "Delete"),

  // Rows of a list or of a small menu: Inbox, pull requests, Actions, Releases, snooze.
  "row.down": any("J", { key: "j" }, { key: "ArrowDown" }),
  "row.up": any("K", { key: "k" }, { key: "ArrowUp" }),
  "row.open": key("Enter", "Enter"),
  "row.back": key("Escape", "Esc"),
  "row.first": key("Home", "Home"),
  "row.last": key("End", "End"),

  "field.down": key("ArrowDown", "↓"),
  "field.submit": key("Enter", "Enter"),
  "field.leave": key("Escape", "Esc"),

  "menu.down": key("ArrowDown", "↓"),
  "menu.up": key("ArrowUp", "↑"),
  "menu.choose": key("Enter", "Enter"),
  "menu.toggle": key(" ", "Space"),
  "menu.close": any("Esc", { key: "Escape" }, { key: "Tab" }),
  "menu.first": key("Home", "Home"),
  "menu.last": key("End", "End"),
  "menu.into": key("ArrowRight", "→"),
  "menu.outOf": key("ArrowLeft", "←"),

  // The icon grid of the project editor.
  "grid.left": key("ArrowLeft", "←"),
  "grid.right": key("ArrowRight", "→"),
  "grid.up": key("ArrowUp", "↑"),
  "grid.down": key("ArrowDown", "↓"),

  "dialog.cancel": key("Escape", "Esc"),
  "dialog.confirm": key("Enter", "Enter"),
  "dialog.next": key("Tab", "Tab", plain),
  "dialog.previous": key("Tab", "Shift Tab", shifted),

  "editor.save": key("Enter", "Mod Enter", { mod: true, shift: false }),
  "editor.cancel": key("Escape", "Esc"),
  // Typing in the Markdown editor (ui/src/editor/). Enter and Tab are left to the page outside a list.
  "editor.newline": key("Enter", "Enter", plain),
  "editor.indent": key("Tab", "Tab", plain),
  "editor.outdent": key("Tab", "Shift Tab", shifted),
  "editor.bold": key("b", "Mod B", { mod: true, shift: false }),
  "editor.italic": key("i", "Mod I", { mod: true, shift: false }),
  "editor.code": key("e", "Mod E", { mod: true, shift: false }),
  "editor.link": key("k", "Mod K", { mod: true, shift: false }),
  "editor.undo": key("z", "Mod Z", { mod: true, shift: false }),
  "editor.redo": any("Mod Shift Z", { key: "z", mod: true, shift: true }, { key: "y", mod: true, shift: false }),
  "box.post": key("Enter", "Mod Enter", mod),
  "box.leave": key("Escape", "Esc"),
  "review.approve": key("Enter", "Mod Enter", { mod: true, shift: false }),
  "review.requestChanges": key("Enter", "Mod Shift Enter", { mod: true, shift: true }),

  "actions.open": any("Enter", { key: "Enter" }, { key: "ArrowRight" }),
  "actions.paneBack": any("Esc", { key: "Escape" }, { key: "ArrowLeft" }),
  "actions.dispatch": key("d", "D"),
  "actions.rerunFailed": key("r", "R", plain),
  "actions.cancel": key("c", "C", plain),

  "inbox.hidden": key("h", "Shift H", shifted),
  "inbox.undo": any("Z", { key: "z" }, { key: "z", mod: true }),
  "inbox.read": key("u", "U", plain),
  "inbox.snooze": key("h", "H", plain),
  "inbox.mute": key("m", "M", plain),
  "inbox.done": key("e", "E", plain),
  "inbox.toggleSelect": key("x", "X", plain),

  "prs.search": key("/", "/"),

  "pr.back": key("Escape", "Esc"),
  "pr.comment": key("r", "R", plain),
  "pr.edit": key("e", "E", plain),
  "pr.review": key("v", "V"),
  "pr.draft": key("d", "D"),
  "pr.retry": key("t", "T"),
  "pr.merge": key("m", "M"),

  "releases.fromTag": any("T", { key: "c" }, { key: "t" }),
  "releases.fromMilestone": key("m", "M"),
  "releases.edit": key("e", "E"),
  "releases.notes": key("n", "N"),

  "sources.toggle": key(" ", "Space"),
  "sources.search": key("/", "/"),
  "sources.save": key("Enter", "↵"),
  "sources.back": key("Escape", "Esc"),

  "appearance.save": key("Enter", "Mod Enter", mod),

  "signIn.submit": key("Enter", "Enter"),
} satisfies Record<string, Binding>;

export type ShortcutId = keyof typeof SHORTCUTS;

function matches(e: KeyPress, chord: Chord): boolean {
  if (e.altKey || (e.ctrlKey || e.metaKey) !== (chord.mod === true)) return false;
  if (chord.shift !== undefined && (e.shiftKey === true) !== chord.shift) return false;
  return chord.key.length === 1 ? e.key.toLowerCase() === chord.key : e.key === chord.key;
}

/** Whether a key press is one of these shortcuts. */
export function pressed(e: KeyPress, ...ids: ShortcutId[]): boolean {
  return ids.some((id) => SHORTCUTS[id].chords.some((chord) => matches(e, chord)));
}

/** Whether the key is a modifier on its own: what is pressed on the way to a chord. */
export function isModifier(e: KeyPress): boolean {
  return ["Shift", "Control", "Alt", "Meta"].includes(e.key);
}

/** The modifier people hold with Enter or a letter: `⌘` on macOS, `Ctrl` elsewhere. */
export function modifierLabel(platform: string): string {
  return /mac|iphone|ipad/i.test(platform) ? "⌘" : "Ctrl";
}

export const MODIFIER = modifierLabel(typeof navigator === "undefined" ? "" : navigator.platform);

/** The key chips of a shortcut, as `["Shift", "C"]`. */
export function chips(id: ShortcutId): string[] {
  return SHORTCUTS[id].chips.map((chip) => (chip === "Mod" ? MODIFIER : chip));
}

/** A shortcut inside a sentence, as `Shift+C`. */
export function keyText(id: ShortcutId): string {
  return chips(id).join("+");
}

/** The value of `aria-keyshortcuts` (WAI-ARIA), from the shortcut's first chord. */
export function ariaKeys(id: ShortcutId): string {
  const chord: Chord = SHORTCUTS[id].chords[0] as Chord;
  const parts: string[] = [];
  if (chord.mod) parts.push(MODIFIER === "⌘" ? "Meta" : "Control");
  if (chord.shift) parts.push("Shift");
  parts.push(chord.key === " " ? "Space" : chord.key.length === 1 ? chord.key.toUpperCase() : chord.key);
  return parts.join("+");
}
