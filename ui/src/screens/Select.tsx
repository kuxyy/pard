import "./Select.css";
import { useCallback, useId, useLayoutEffect, useRef, useState, type KeyboardEvent } from "react";
import { createPortal } from "react-dom";
import { pressed } from "../shortcuts/registry.ts";
import { usePresence } from "./use-presence.ts";
import { flattenOptions, isGroup, placeBox, shownLabel, stepActive, type SelectItem, type SelectOption } from "./select-menu.ts";

interface Props {
  value: string;
  /** The choices, flat or grouped, in the order shown. */
  options: readonly SelectItem[];
  /** Called only when another option is picked. */
  onChange: (value: string) => void;
  /** The screen's own look; the default is the filter bar's menu (docs/design.md › Select). */
  className?: string | undefined;
  disabled?: boolean | undefined;
  id?: string | undefined;
  "aria-label"?: string | undefined;
  "aria-labelledby"?: string | undefined;
  "aria-invalid"?: boolean | undefined;
  "aria-describedby"?: string | undefined;
  /** The field's name, for the form that focuses its first invalid input. */
  "data-input"?: string | undefined;
  /** The command that opens it from the palette (CommandPalette.tsx). */
  "data-command"?: string | undefined;
}

/**
 * Every drop-down of the app (the native `<select>` is banned by ESLint `pard/no-native-select`:
 * the OS draws its list, ignoring the theme). The focus stays on the trigger: `Enter`, `Space` or
 * an arrow open the list, the arrows move, `Enter` or `Space` pick, `Esc` closes unchanged and
 * `Tab` closes on the way to the next control.
 */
export function Select({ value, options, onChange, className, disabled, id, ...rest }: Props) {
  const ownId = useId();
  const triggerId = id ?? `${ownId}-trigger`;
  const listId = `${ownId}-list`;
  const choices = flattenOptions(options);
  const selected = choices.findIndex((o) => o.value === value);
  // The active option while the list is open, `null` while it is closed.
  const [at, setAt] = useState<number | null>(null);
  const open = at !== null && !disabled && choices.length > 0;
  const active = open ? Math.min(at, choices.length - 1) : 0;
  const trigger = useRef<HTMLButtonElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const present = usePresence(open, list);
  // The option that stays highlighted while the list leaves.
  const [lastActive, setLastActive] = useState(0);
  if (open && active !== lastActive) setLastActive(active);
  const highlighted = open ? active : lastActive;

  const show = () => setAt(Math.max(0, selected));
  const close = () => setAt(null);
  const pick = (option: SelectOption | undefined) => {
    close();
    trigger.current?.focus();
    if (option !== undefined && option.value !== value) onChange(option.value);
  };

  const place = useCallback(() => {
    const button = trigger.current;
    const menu = list.current;
    if (button === null || menu === null) return;
    const from = button.getBoundingClientRect();
    menu.style.minWidth = `${from.width}px`;
    // The list is in <body>: it takes the trigger's font, which a screen may set to the mono one.
    menu.style.fontFamily = getComputedStyle(button).fontFamily;
    const { top, left } = placeBox(
      from,
      { width: menu.offsetWidth, height: menu.offsetHeight },
      { width: window.innerWidth, height: window.innerHeight },
    );
    menu.style.top = `${top}px`;
    menu.style.left = `${left}px`;
    // It grows from the trigger: from above it when the list opened there.
    menu.style.setProperty("--surface-origin", top < from.top ? "left bottom" : "left top");
  }, []);

  // After every render: the options may change under an open list.
  useLayoutEffect(() => {
    if (open) place();
  });

  useLayoutEffect(() => {
    if (!open) return;
    const outside = (e: PointerEvent) => {
      if (!(e.target instanceof Node)) return;
      if (!trigger.current?.contains(e.target) && !list.current?.contains(e.target)) setAt(null);
    };
    window.addEventListener("pointerdown", outside, true);
    window.addEventListener("resize", place);
    window.addEventListener("scroll", place, true);
    return () => {
      window.removeEventListener("pointerdown", outside, true);
      window.removeEventListener("resize", place);
      window.removeEventListener("scroll", place, true);
    };
  }, [open, place]);

  // The active option stays in view while the arrows move.
  useLayoutEffect(() => {
    if (open) list.current?.querySelector(`[data-at="${active}"]`)?.scrollIntoView({ block: "nearest" });
  }, [open, active]);

  // Keys the list takes go no further: a dialog's Esc or a screen's Enter must not act on them too.
  const take = (e: KeyboardEvent) => {
    e.preventDefault();
    e.stopPropagation();
  };

  const onKeyDown = (e: KeyboardEvent) => {
    if (!open) {
      if (!pressed(e, "menu.choose", "menu.toggle", "menu.down", "menu.up")) return;
      take(e);
      show();
    } else if (pressed(e, "menu.down", "menu.up")) {
      take(e);
      setAt(stepActive(active, pressed(e, "menu.down") ? 1 : -1, choices.length));
    } else if (pressed(e, "menu.choose", "menu.toggle")) {
      take(e);
      pick(choices[active]);
    } else if (pressed(e, "menu.close")) {
      // Tab keeps its default: the focus moves on as from any button.
      if (!pressed(e, "dialog.next", "dialog.previous")) take(e);
      close();
    }
  };

  let next = 0;
  const option = (o: SelectOption) => {
    const index = next++;
    return (
      <div
        key={o.value}
        id={`${listId}-${index}`}
        data-at={index}
        role="option"
        aria-selected={index === selected}
        className={index === highlighted ? "select-option active" : "select-option"}
        // Movement, not entry: a list scrolled by the arrows slides options under a still cursor.
        onMouseMove={() => setAt(index)}
        onClick={(e) => {
          e.stopPropagation();
          pick(o);
        }}
      >
        <span className="select-option-label">{o.label}</span>
        <span className={index === selected ? "select-check menu-check" : "select-check"} aria-hidden="true" />
      </div>
    );
  };

  return (
    <>
      <button
        {...rest}
        ref={trigger}
        id={triggerId}
        type="button"
        role="combobox"
        aria-haspopup="listbox"
        aria-expanded={open}
        aria-controls={open ? listId : undefined}
        aria-activedescendant={open ? `${listId}-${active}` : undefined}
        data-value={value}
        disabled={disabled}
        className={className ? `select ${className}` : "select"}
        onClick={(e) => {
          // WebKit does not focus a clicked button, and the keys go to the focused one.
          e.currentTarget.focus();
          if (open) close();
          else show();
        }}
        onKeyDown={onKeyDown}
        // Space would click the button on release, opening the list it just closed.
        onKeyUp={(e) => {
          if (pressed(e, "menu.toggle")) e.preventDefault();
        }}
        onBlur={close}
      >
        <span className="select-value">{shownLabel(choices, value)}</span>
        <span className="select-chevron" aria-hidden="true" />
      </button>
      {present &&
        createPortal(
          <div
            ref={list}
            id={listId}
            className="select-menu surface"
            data-state={open ? "open" : "closed"}
            aria-hidden={!open || undefined}
            role="listbox"
            aria-label={rest["aria-label"]}
            aria-labelledby={rest["aria-label"] ? undefined : (rest["aria-labelledby"] ?? triggerId)}
            // The focus stays on the trigger, and a dialog that closes on a press outside it does
            // not take a press on this list, which lives in <body>, for one.
            onMouseDown={(e) => {
              e.preventDefault();
              e.stopPropagation();
            }}
          >
            {options.map((item) =>
              isGroup(item) ? (
                <div key={item.label} role="group" aria-label={item.label}>
                  <div className="select-group-label" aria-hidden="true">
                    {item.label}
                  </div>
                  {item.options.map(option)}
                </div>
              ) : (
                option(item)
              ),
            )}
          </div>,
          document.body,
        )}
    </>
  );
}
