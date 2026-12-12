import { useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent } from "react";
import type { PriorityIconsView } from "../ipc/bindings.ts";
import { PriorityIcon } from "../icons/PriorityIcon.tsx";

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

  useEffect(() => {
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
    switch (e.key) {
      case "ArrowDown":
        e.preventDefault();
        setAt((n) => (n + 1) % STYLES.length);
        break;
      case "ArrowUp":
        e.preventDefault();
        setAt((n) => (n - 1 + STYLES.length) % STYLES.length);
        break;
      case "Enter":
      case " ": {
        e.preventDefault();
        const style = STYLES[at];
        if (style) pick(style.value);
        break;
      }
      case "Escape":
      case "Tab":
        e.preventDefault();
        close();
        break;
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
          if (e.key === "ArrowDown" && !open) {
            e.preventDefault();
            e.stopPropagation();
            show();
          }
        }}
      >
        Display
      </button>
      {open && (
        <div ref={menu} className="menu" role="menu" aria-label="Display" onKeyDown={onMenuKey}>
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
