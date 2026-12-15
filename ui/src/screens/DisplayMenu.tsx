import "./DisplayMenu.css";
import { useLayoutEffect, useRef, useState, type KeyboardEvent } from "react";
import type { PriorityIconsView } from "../ipc/bindings.ts";
import { PriorityIcon } from "../icons/PriorityIcon.tsx";
import { pressed } from "../shortcuts/registry.ts";
import { usePresence } from "./use-presence.ts";

interface Props {
  priorityIcons: PriorityIconsView;
  onPriorityIcons: (icons: PriorityIconsView) => void;
}

const STYLES: readonly { value: PriorityIconsView; label: string }[] = [
  { value: "Lines", label: "Lines" },
  { value: "Bars", label: "Bars" },
];

/**
 * How the list looks: for now, the priority icon style. A button that opens a small menu;
 * `↑`/`↓` move, `Enter` or `Space` pick and close, `Esc` closes. The menu keeps its keys from
 * the list underneath.
 */
export function DisplayMenu({ priorityIcons, onPriorityIcons }: Props) {
  const [open, setOpen] = useState(false);
  const [at, setAt] = useState(0);
  const button = useRef<HTMLButtonElement>(null);
  const menu = useRef<HTMLDivElement>(null);
  const present = usePresence(open, menu);

  const show = () => {
    setAt(Math.max(0, STYLES.findIndex((s) => s.value === priorityIcons)));
    setOpen(true);
  };
  const close = () => {
    setOpen(false);
    button.current?.focus();
  };
  const pick = (value: PriorityIconsView) => {
    if (value !== priorityIcons) onPriorityIcons(value);
    close();
  };

  useLayoutEffect(() => {
    if (!open) return;
    menu.current?.querySelectorAll<HTMLElement>("[role=menuitemradio]")[at]?.focus();
  }, [open, at]);

  // A click anywhere else closes it.
  useLayoutEffect(() => {
    if (!open) return;
    const onDown = (e: MouseEvent) => {
      const root = menu.current?.parentElement;
      if (root && e.target instanceof Node && !root.contains(e.target)) setOpen(false);
    };
    window.addEventListener("mousedown", onDown);
    return () => window.removeEventListener("mousedown", onDown);
  }, [open]);

  const onMenuKey = (e: KeyboardEvent) => {
    e.stopPropagation();
    if (pressed(e, "menu.down", "menu.up")) {
      e.preventDefault();
      const step = pressed(e, "menu.down") ? 1 : -1;
      setAt((n) => (n + step + STYLES.length) % STYLES.length);
    } else if (pressed(e, "menu.choose", "menu.toggle")) {
      e.preventDefault();
      const style = STYLES[at];
      if (style) pick(style.value);
    } else if (pressed(e, "menu.close")) {
      e.preventDefault();
      close();
    }
  };

  return (
    <div className="display">
      <button
        ref={button}
        type="button"
        className="button secondary display-button"
        aria-haspopup="menu"
        aria-expanded={open}
        onClick={() => (open ? setOpen(false) : show())}
        onKeyDown={(e) => {
          if (pressed(e, "menu.down") && !open) {
            e.preventDefault();
            e.stopPropagation();
            show();
          }
        }}
      >
        Display
      </button>
      {present && (
        <div
          ref={menu}
          className="menu surface"
          data-state={open ? "open" : "closed"}
          aria-hidden={!open || undefined}
          role="menu"
          aria-label="Display"
          onKeyDown={onMenuKey}
        >
          <div className="menu-heading" id="display-priority">
            Priority icons
          </div>
          <div role="group" aria-labelledby="display-priority">
            {STYLES.map((s, index) => (
              <div
                key={s.value}
                role="menuitemradio"
                aria-checked={s.value === priorityIcons}
                tabIndex={index === at ? 0 : -1}
                className={index === at ? "option active" : "option"}
                onMouseEnter={() => setAt(index)}
                onClick={() => pick(s.value)}
              >
                <span className="menu-icons" aria-hidden="true">
                  <PriorityIcon level="high" style={s.value} />
                  <PriorityIcon level="urgent" style={s.value} />
                </span>
                <span className="option-label">{s.label}</span>
                <span className="spacer" />
                {s.value === priorityIcons && <span className="menu-check" aria-hidden="true" />}
              </div>
            ))}
          </div>
        </div>
      )}
    </div>
  );
}
