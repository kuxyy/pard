import { useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { PriorityIcon } from "../icons/PriorityIcon.tsx";
import { StatusIcon } from "../icons/StatusIcon.tsx";
import type { PriorityIconsView } from "../ipc/bindings.ts";
import { filterChoices } from "./field-edit.ts";
import type { PlanningChoice, PlanningMenu, PriorityHint } from "./planning.ts";
import { keyText, pressed } from "../shortcuts/registry.ts";
import { placeBox } from "./select-menu.ts";
import { usePlacement } from "./use-popover.ts";
import { placeAt } from "./context-menu.ts";

/** Where the menu or the note opens: under this box, or above it when there is no room below. */
export interface Anchor {
  left: number;
  top: number;
  bottom: number;
  right?: number;
  /** The button or row it was measured from: read again while open, so a resize moves the menu. */
  element?: Element;
  /** Opens as a submenu of a box with these sides, its first option level with `top`. */
  beside?: { left: number; right: number };
}

/** docs/design.md › Menu with search: 210 px wide, 36 px search, 32 px options, 4 px padding. */
const WIDTH = 210;
const SEARCH = 36;
const OPTION = 32;
const PADDING = 4;
/** Options shown before the list scrolls. */
const VISIBLE = 8;

/**
 * The menu's top-left corner: under the anchor, or above it when it would leave the window.
 * Beside a box, as a context menu's submenu: to its right, else to its left, inside the window.
 */
export function placeMenu(anchor: Anchor, height: number, view: { width: number; height: number }) {
  if (anchor.beside !== undefined) {
    const { left, right } = anchor.beside;
    // Too low, it moves up only as far as it must, so it stays next to the item that opened it.
    const at = { x: right, y: anchor.top - SEARCH - PADDING - 1 };
    return placeAt(at, { width: WIDTH, height }, view, left, view.height);
  }
  return placeBox(anchor, { width: WIDTH, height }, view);
}

/** The anchor where its element is now; as measured when the element is gone or hidden. */
export function liveAnchor(anchor: Anchor): Anchor {
  if (anchor.element?.isConnected !== true) return anchor;
  const { left, top, right, bottom, width, height } = anchor.element.getBoundingClientRect();
  return width === 0 && height === 0 ? anchor : { ...anchor, left, top, right, bottom };
}

interface MenuProps {
  target: PlanningMenu;
  anchor: Anchor;
  priorityIcons: PriorityIconsView;
  /** Owners in view with no Priority field: one line each under the priority options. */
  hints?: readonly PriorityHint[];
  onHint?: (hint: PriorityHint) => void;
  onPick: (choice: PlanningChoice) => void;
  /** Esc, Tab or a click outside: closes with nothing changed. */
  onClose: () => void;
}

/**
 * The status, priority, estimate or milestone menu (Figma `75:2342`, `77:2802`): a search field
 * on top, then the options in GitHub's order with their icons and a check on the current one.
 * Typing filters, `↑`/`↓` move, `Enter` picks, `Esc` closes. An option a repository of the
 * selection lacks is listed but cannot be picked, and says why.
 */
export function FieldMenu({ target, anchor, priorityIcons, hints = [], onHint, onPick, onClose }: MenuProps) {
  const what = target.field.toLowerCase();
  return <ChoiceMenu
    anchor={anchor}
    title={`Set ${what} of ${target.label}`}
    search={`Find ${what === "estimate" ? "an" : "a"} ${what}`}
    placeholder={`Change ${what}…`}
    field={target.fieldName}
    choices={target.choices}
    initial={target.current === null ? 0 : target.choices.indexOf(target.current)}
    empty={target.empty ?? undefined}
    selected={(choice) => choice === target.current}
    marker={(choice) => fieldMarker(choice, priorityIcons)}
    hints={target.field === "Priority" ? hints : []}
    onHint={onHint}
    onPick={onPick}
    onClose={onClose}
  />;
}

/** The icon of a status or priority option, here and in a row's context menu. */
export function fieldMarker(choice: Pick<PlanningChoice, "tone" | "level">, priorityIcons: PriorityIconsView): ReactNode {
  return <>
    {choice.tone !== null && <StatusIcon tone={choice.tone} />}
    {choice.level !== null && <PriorityIcon level={choice.level} style={priorityIcons} />}
  </>;
}

/** What an option may say besides its name: a date, and why it cannot be picked. */
interface Choosable {
  name: string;
  id: string | null;
  detail?: string | null;
  overdue?: boolean;
  disabled?: boolean;
  reason?: string | null;
}

interface ChoiceProps<T> {
  anchor: Anchor;
  title: string;
  search: string;
  placeholder: string;
  field: string;
  choices: readonly T[];
  initial?: number;
  empty?: string;
  selected: (choice: T) => boolean;
  marker: (choice: T) => ReactNode;
  hints?: readonly PriorityHint[];
  onHint?: ((hint: PriorityHint) => void) | undefined;
  onPick: (choice: T) => void;
  onClose: () => void;
}

/** The room under the options for the reason an option cannot be picked, and the Priority hints. */
const REASON = 40;
const HINT = 44;

export function ChoiceMenu<T extends Choosable>({
  anchor, title, search, placeholder, field, choices, initial = 0, empty = "No matches", selected, marker, hints = [], onHint, onPick, onClose,
}: ChoiceProps<T>) {
  const listId = `field-menu-${field.toLowerCase().replaceAll(" ", "-")}`;
  const [text, setText] = useState("");
  const shown = filterChoices(choices, text);
  const [at, setAt] = useState(() => Math.max(0, initial));
  const active = Math.min(at, shown.length - 1);
  const root = useRef<HTMLDivElement>(null);
  const list = useRef<HTMLDivElement>(null);

  const anyDisabled = choices.some((c) => c.disabled === true);
  const height =
    SEARCH + 2 * PADDING + OPTION * Math.min(Math.max(choices.length, 1), VISIBLE) +
    (anyDisabled ? REASON : 0) + HINT * hints.length;
  const place = placeMenu(anchor, height, { width: window.innerWidth, height: window.innerHeight });
  // The height counts every choice, so typing in the search does not move the menu.
  usePlacement(true, root, (size, view) => placeMenu(liveAnchor(anchor), Math.max(height, size.height), view));

  // The active option stays in view while the arrows move.
  useLayoutEffect(() => {
    list.current?.querySelector<HTMLElement>(`[data-at="${active}"]`)?.scrollIntoView({ block: "nearest" });
  }, [active]);

  // A click anywhere else closes it.
  useLayoutEffect(() => {
    const onDown = (e: MouseEvent) => {
      if (e.target instanceof Node && !root.current?.contains(e.target)) onClose();
    };
    window.addEventListener("mousedown", onDown);
    return () => window.removeEventListener("mousedown", onDown);
  }, [onClose]);

  // The focus stays in the search field, where the list's and the detail's keys do nothing.
  const onKey = (e: KeyboardEvent) => {
    if (pressed(e, "menu.down", "menu.up")) {
      e.preventDefault();
      const step = pressed(e, "menu.down") ? 1 : -1;
      if (shown.length > 0) setAt((active + step + shown.length) % shown.length);
    } else if (pressed(e, "menu.choose")) {
      e.preventDefault();
      const choice = shown[active];
      if (choice && choice.disabled !== true) onPick(choice);
    } else if (pressed(e, "menu.close")) {
      e.preventDefault();
      onClose();
    }
  };

  return (
    <div
      ref={root}
      className="menu field-menu surface"
      role="dialog"
      aria-label={title}
      style={{ top: place.top, left: place.left }}
      onKeyDown={onKey}
      // The search keeps the focus on any click inside the menu (an option, "No matches", the
      // padding), so its keys keep working; a click in the search itself places the caret.
      onMouseDown={(e) => {
        if (!(e.target instanceof HTMLInputElement)) e.preventDefault();
      }}
    >
      <input
        className="field-menu-search"
        role="combobox"
        aria-label={search}
        aria-expanded="true"
        aria-controls={listId}
        aria-activedescendant={shown.length > 0 ? `${listId}-${active}` : undefined}
        placeholder={placeholder}
        autoFocus
        value={text}
        onChange={(e) => {
          setText(e.target.value);
          setAt(0);
        }}
      />
      <div ref={list} id={listId} className="field-menu-list" role="listbox" aria-label={field}>
        {shown.length === 0 ? (
          // eslint-disable-next-line pard/empty-state -- Inline result in the menu, not a full screen.
          <div className="field-menu-empty secondary">{text.trim() ? "No matches" : empty}</div>
        ) : (
          shown.map((choice, index) => (
            <div
              key={choice.id ?? "none"}
              id={`${listId}-${index}`}
              data-at={index}
              role="option"
              aria-selected={index === active}
              // role="option" takes no aria-checked (WAI-ARIA 1.2): the current value says so
              // in its name, as the check says it on screen.
              aria-label={optionName(choice, selected(choice))}
              aria-disabled={choice.disabled === true ? true : undefined}
              className={`${index === active ? "option active" : "option"}${choice.disabled === true ? " disabled" : ""}`}
              onMouseEnter={() => setAt(index)}
              onClick={() => choice.disabled !== true && onPick(choice)}
            >
              {marker(choice)}
              <span className="option-label">{choice.name}</span>
              {choice.detail != null && (
                <span className={choice.overdue === true ? "option-detail overdue" : "option-detail secondary"}>{choice.detail}</span>
              )}
              <span className="spacer" />
              {selected(choice) && <span className="menu-check" aria-hidden="true" />}
            </div>
          ))
        )}
      </div>
      {shown[active]?.disabled === true && (
        <p className="field-menu-reason secondary" role="status">
          {shown[active]?.reason}
        </p>
      )}
      {hints.map((hint) => (
        <div key={hint.owner} className="field-menu-hint">
          <button type="button" className="field-menu-hint-link" onClick={() => onHint?.(hint)}>
            {hint.text}
          </button>
          <span className="secondary">then press {keyText("app.sync")}</span>
        </div>
      ))}
    </div>
  );
}

/** An option's accessible name: its date and its check, in words. */
function optionName(choice: Choosable, current: boolean): string | undefined {
  if (!current && choice.detail == null && choice.disabled !== true) return undefined;
  return [choice.name, choice.detail, current ? "current value" : null].filter((part) => part != null).join(", ");
}

/** How long a note stays when nothing else closes it. */
export const NOTE_MS = 4000;

/** The box a menu or a note opens under `element`, or in the middle of the window when there is none. */
export function anchorOf(element: Element | null): Anchor {
  if (element !== null) {
    const box = element.getBoundingClientRect();
    return { left: box.left, top: box.top, right: box.right, bottom: box.bottom, element };
  }
  const middle = window.innerHeight / 3;
  return { left: window.innerWidth / 2 - 105, top: middle, bottom: middle };
}

/**
 * A one-line note where the menu would open, when a planning key cannot open it (the note says
 * why) or the engine refused the change. Any key, a
 * click or `NOTE_MS` close it; the key still does what it does.
 */
export function FieldNote({ text, anchor, onClose }: { text: string; anchor: Anchor; onClose: () => void }) {
  const note = useRef<HTMLParagraphElement>(null);
  const place = placeMenu(anchor, SEARCH, { width: window.innerWidth, height: window.innerHeight });
  usePlacement(true, note, (size, view) => placeMenu(liveAnchor(anchor), size.height, view));
  useEffect(() => {
    const timer = setTimeout(onClose, NOTE_MS);
    // Added after the key that opened it has passed.
    const close = () => onClose();
    const listen = setTimeout(() => {
      window.addEventListener("keydown", close, true);
      window.addEventListener("mousedown", close, true);
    });
    return () => {
      clearTimeout(timer);
      clearTimeout(listen);
      window.removeEventListener("keydown", close, true);
      window.removeEventListener("mousedown", close, true);
    };
  }, [onClose]);
  return (
    <p ref={note} className="field-note surface" role="status" style={{ top: place.top, left: place.left }}>
      {text}
    </p>
  );
}
