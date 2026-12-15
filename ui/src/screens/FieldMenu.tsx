import { useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { PriorityIcon } from "../icons/PriorityIcon.tsx";
import { StatusIcon } from "../icons/StatusIcon.tsx";
import type { PriorityIconsView } from "../ipc/bindings.ts";
import { filterChoices, type BulkEditTarget, type FieldChoice } from "./field-edit.ts";
import { pressed } from "../shortcuts/registry.ts";
import { placeBox } from "./select-menu.ts";
import { placeAt } from "./context-menu.ts";

/** Where the menu or the note opens: under this box, or above it when there is no room below. */
export interface Anchor {
  left: number;
  top: number;
  bottom: number;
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

interface MenuProps {
  target: BulkEditTarget;
  anchor: Anchor;
  priorityIcons: PriorityIconsView;
  onPick: (choice: FieldChoice) => void;
  /** Esc, Tab or a click outside: closes with nothing changed. */
  onClose: () => void;
}

/**
 * The status or priority menu (Figma `75:2342`, `77:2802`): a search field on top, then the
 * Project's options in its order with their icons and a check on the current one. Typing
 * filters, `↑`/`↓` move, `Enter` picks, `Esc` closes.
 */
export function FieldMenu({ target, anchor, priorityIcons, onPick, onClose }: MenuProps) {
  const what = target.role === "Status" ? "status" : "priority";
  return <ChoiceMenu
    anchor={anchor}
    title={`Set ${what} of ${target.label}`}
    search={`Find a ${what}`}
    placeholder={target.role === "Status" ? "Change status…" : "Change priority…"}
    field={target.fieldName}
    choices={target.choices}
    initial={target.current === null ? 0 : target.choices.indexOf(target.current)}
    selected={(choice) => choice === target.current}
    marker={(choice) => fieldMarker(choice, priorityIcons)}
    onPick={onPick}
    onClose={onClose}
  />;
}

/** The icon of a status or priority option, here and in a row's context menu. */
export function fieldMarker(choice: FieldChoice, priorityIcons: PriorityIconsView): ReactNode {
  return <>
    {choice.tone !== null && <StatusIcon tone={choice.tone} />}
    {choice.level !== null && <PriorityIcon level={choice.level} style={priorityIcons} />}
  </>;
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
  onPick: (choice: T) => void;
  onClose: () => void;
}

export function ChoiceMenu<T extends { name: string; id: string | null }>({
  anchor, title, search, placeholder, field, choices, initial = 0, empty = "No matches", selected, marker, onPick, onClose,
}: ChoiceProps<T>) {
  const listId = `field-menu-${field.toLowerCase().replaceAll(" ", "-")}`;
  const [text, setText] = useState("");
  const shown = filterChoices(choices, text);
  const [at, setAt] = useState(() => Math.max(0, initial));
  const active = Math.min(at, shown.length - 1);
  const root = useRef<HTMLDivElement>(null);
  const list = useRef<HTMLDivElement>(null);

  const height = SEARCH + 2 * PADDING + OPTION * Math.min(Math.max(choices.length, 1), VISIBLE);
  const place = placeMenu(anchor, height, { width: window.innerWidth, height: window.innerHeight });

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
      if (choice) onPick(choice);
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
              aria-label={selected(choice) ? `${choice.name}, current value` : undefined}
              className={index === active ? "option active" : "option"}
              onMouseEnter={() => setAt(index)}
              onClick={() => onPick(choice)}
            >
              {marker(choice)}
              <span className="option-label">{choice.name}</span>
              <span className="spacer" />
              {selected(choice) && <span className="menu-check" aria-hidden="true" />}
            </div>
          ))
        )}
      </div>
    </div>
  );
}

/** How long a note stays when nothing else closes it. */
export const NOTE_MS = 4000;

/** A note under `element`, or in the middle of the window when there is none. */
export function noteAnchor(element: Element | null): Anchor {
  if (element !== null) {
    const box = element.getBoundingClientRect();
    return { left: box.left, top: box.top, bottom: box.bottom };
  }
  const middle = window.innerHeight / 3;
  return { left: window.innerWidth / 2 - 105, top: middle, bottom: middle };
}

/**
 * A one-line note where the menu would open, when `S` or `P` cannot open it (the issue is in no
 * chosen Project, the Project has no such field) or the engine refused the change. Any key, a
 * click or `NOTE_MS` close it; the key still does what it does.
 */
export function FieldNote({ text, anchor, onClose }: { text: string; anchor: Anchor; onClose: () => void }) {
  const place = placeMenu(anchor, SEARCH, { width: window.innerWidth, height: window.innerHeight });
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
    <p className="field-note surface" role="status" style={{ top: place.top, left: place.left }}>
      {text}
    </p>
  );
}
