import "./ContextMenu.css";
import { useLayoutEffect, useRef, useState, type KeyboardEvent, type RefObject } from "react";
import { createPortal } from "react-dom";
import { KeyChips } from "../shortcuts/KeyChips.tsx";
import { ariaKeys, chips, pressed } from "../shortcuts/registry.ts";
import { ChevronIcon } from "../icons/GitHubIcons.tsx";
import { usePresence } from "./use-presence.ts";
import {
  hoverMenu,
  isItem,
  moveMenu,
  openLevels,
  placeAt,
  type MenuEntry,
  type MenuItem,
  type MenuMove,
  type MenuState,
} from "./context-menu.ts";

/** An open context menu: what it offers and where. */
export interface ContextMenuRequest {
  label: string;
  entries: readonly MenuEntry[];
  /** The pointer, or the focused row's corner, in viewport coordinates. */
  x: number;
  y: number;
  /** Opened with the keyboard: the first item starts active. */
  keyboard: boolean;
  /** Where the menu ends when it has to open upwards, if not at `y`: the focused row's top. */
  flipY?: number;
}

interface Props {
  /** `null` while closed. */
  request: ContextMenuRequest | null;
  /** Closes with nothing chosen (`Esc`, `Tab`, a press outside): the caller restores the focus. */
  onClose: () => void;
}

/**
 * The context menu of a row, for any list. It takes the focus: the arrows, `Home` and `End` move,
 * `→`/`←` go into and out of a submenu, `Enter` or `Space` choose, `Esc` leaves the submenu and
 * then the menu. Choosing closes it first, so what the item opens keeps the focus.
 */
export function ContextMenu({ request, onClose }: Props) {
  // The first level: it carries the transitions every level shares, so the exit is its own.
  const surface = useRef<HTMLDivElement>(null);
  const open = request !== null;
  const present = usePresence(open, surface);
  // What keeps being drawn while the menu leaves. Each opening starts with fresh state.
  const [shown, setShown] = useState({ request, opening: 0 });
  if (request !== null && request !== shown.request) setShown({ request, opening: shown.opening + 1 });
  if (!present || shown.request === null) return null;
  return createPortal(
    <Menu key={shown.opening} surface={surface} request={shown.request} open={open} onClose={onClose} />,
    document.body,
  );
}

function Menu({
  surface,
  request,
  open,
  onClose,
}: {
  surface: RefObject<HTMLDivElement | null>;
  request: ContextMenuRequest;
  open: boolean;
  onClose: () => void;
}) {
  const { entries } = request;
  const [state, setState] = useState<MenuState>(() =>
    request.keyboard ? moveMenu(entries, [-1], "first") : [-1],
  );
  const levels = openLevels(entries, state);
  const root = useRef<HTMLDivElement>(null);
  const menus = useRef<(HTMLDivElement | null)[]>([]);

  // The focus is on the deepest menu the keys are in.
  useLayoutEffect(() => {
    if (!open) return;
    const depth = (state[levels.length - 1] ?? -1) >= 0 ? levels.length - 1 : Math.max(0, levels.length - 2);
    menus.current[depth]?.focus({ preventScroll: true });
  }, [open, state, levels.length]);

  useLayoutEffect(() => {
    levels.forEach((_, depth) => {
      const menu = menus.current[depth];
      if (!menu) return;
      const view = { width: window.innerWidth, height: window.innerHeight };
      // The layout size: a surface still growing in would measure smaller.
      const box = { width: menu.offsetWidth, height: menu.offsetHeight };
      const parent = menus.current[depth - 1];
      const item = parent?.querySelector<HTMLElement>(`[data-at="${state[depth - 1]}"]`);
      let place;
      if (parent && item) {
        const beside = parent.getBoundingClientRect();
        // The submenu's first item lines up with the item that opened it.
        const lead = (menu.firstElementChild as HTMLElement | null)?.offsetTop ?? 0;
        place = placeAt({ x: beside.right, y: item.getBoundingClientRect().top - lead - 1 }, box, view, beside.left);
      } else {
        place = placeAt(request, box, view, request.x, request.flipY);
      }
      menu.style.left = `${place.left}px`;
      menu.style.top = `${place.top}px`;
      menu.style.setProperty("--surface-origin", place.origin);
      menu.querySelector(`[data-at="${state[depth]}"]`)?.scrollIntoView({ block: "nearest" });
    });
  });

  useLayoutEffect(() => {
    if (!open) return;
    const outside = (e: PointerEvent) => {
      if (e.target instanceof Node && !root.current?.contains(e.target)) onClose();
    };
    window.addEventListener("pointerdown", outside, true);
    window.addEventListener("resize", onClose);
    window.addEventListener("blur", onClose);
    return () => {
      window.removeEventListener("pointerdown", outside, true);
      window.removeEventListener("resize", onClose);
      window.removeEventListener("blur", onClose);
    };
  }, [open, onClose]);

  const choose = (item: MenuItem, from: MenuState) => {
    if (item.disabled) return;
    if (item.children !== undefined) {
      setState(moveMenu(entries, from, "in"));
      return;
    }
    onClose();
    item.run?.();
  };

  const onKeyDown = (e: KeyboardEvent) => {
    // The keys the menu takes go no further: the screen under it must not act on them too.
    e.stopPropagation();
    const move = (by: MenuMove) => {
      e.preventDefault();
      setState((now) => moveMenu(entries, now, by));
    };
    if (pressed(e, "menu.down")) return move("down");
    if (pressed(e, "menu.up")) return move("up");
    if (pressed(e, "menu.first")) return move("first");
    if (pressed(e, "menu.last")) return move("last");
    if (pressed(e, "menu.into")) return move("in");
    if (pressed(e, "menu.outOf")) return move("out");
    if (pressed(e, "menu.choose", "menu.toggle")) {
      e.preventDefault();
      const depth = levels.length - 1;
      const inSubmenu = (state[depth] ?? -1) >= 0 ? depth : depth - 1;
      const at = state[inSubmenu] ?? -1;
      const item = levels[inSubmenu]?.[at];
      if (isItem(item)) choose(item, [...state.slice(0, inSubmenu), at]);
      return;
    }
    if (pressed(e, "menu.close")) {
      e.preventDefault();
      if (state.length > 1 && !pressed(e, "dialog.next", "dialog.previous")) setState(moveMenu(entries, state, "out"));
      else onClose();
      return;
    }
    const index = entries.findIndex((entry) => isItem(entry) && entry.shortcut !== undefined && pressed(e, entry.shortcut));
    const item = entries[index];
    if (isItem(item)) {
      e.preventDefault();
      setState(hoverMenu(entries, [-1], 0, index));
      choose(item, [index]);
    }
  };

  return (
    <div
      ref={root}
      className="context-menu"
      onKeyDown={onKeyDown}
      // The system's menu never shows over this one.
      onContextMenu={(e) => e.preventDefault()}
    >
      {levels.map((level, depth) => {
        const active = state[depth] ?? -1;
        const parent = depth === 0 ? undefined : levels[depth - 1]?.[state[depth - 1] ?? -1];
        const id = (index: number) => `context-menu-${depth}-${index}`;
        return (
          <div
            key={depth === 0 ? "root" : `${depth}-${state[depth - 1]}`}
            ref={(element) => {
              menus.current[depth] = element;
              if (depth === 0) surface.current = element;
            }}
            className="context-menu-list surface"
            data-state={open ? "open" : "closed"}
            role="menu"
            aria-label={isItem(parent) ? parent.label : request.label}
            aria-activedescendant={active >= 0 ? id(active) : undefined}
            aria-hidden={!open || undefined}
            tabIndex={-1}
          >
            {level.map((entry, index) =>
              isItem(entry) ? (
                <div
                  key={index}
                  id={id(index)}
                  data-at={index}
                  className={index === active ? "context-menu-item active" : "context-menu-item"}
                  role="menuitem"
                  // As in the S and P menus, the current value says so in its name. A reason is a
                  // description, not part of the name.
                  aria-label={entry.checked === true ? `${entry.label}, current value` : entry.label}
                  aria-describedby={entry.reason === undefined ? undefined : `${id(index)}-reason`}
                  aria-disabled={entry.disabled || undefined}
                  aria-haspopup={entry.children === undefined ? undefined : "menu"}
                  aria-expanded={entry.children === undefined ? undefined : index === active && levels.length > depth + 1}
                  aria-keyshortcuts={entry.shortcut === undefined ? undefined : ariaKeys(entry.shortcut)}
                  // Movement, not entry: a menu opened under a still pointer highlights nothing.
                  onMouseMove={() => setState((now) => hoverMenu(entries, now, depth, index))}
                  onClick={() => choose(entry, [...state.slice(0, depth), index])}
                >
                  {entry.icon !== undefined && <span className="context-menu-icon">{entry.icon}</span>}
                  <span className="context-menu-label">
                    {entry.label}
                    {entry.reason !== undefined && (
                      <span id={`${id(index)}-reason`} className="context-menu-reason">
                        {entry.reason}
                      </span>
                    )}
                  </span>
                  {entry.checked === true && <span className="menu-check" aria-hidden="true" />}
                  {entry.shortcut !== undefined && (
                    <span className="context-menu-keys" aria-hidden="true">
                      <KeyChips keys={chips(entry.shortcut)} />
                    </span>
                  )}
                  {entry.children !== undefined && <ChevronIcon direction="right" size={12} className="context-menu-chevron" />}
                </div>
              ) : (
                <div key={index} className="context-menu-separator" role="separator" />
              ),
            )}
          </div>
        );
      })}
    </div>
  );
}
