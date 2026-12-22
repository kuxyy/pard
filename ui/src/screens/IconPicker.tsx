import "./IconPicker.css";
import { useId, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent, type RefObject } from "react";
import { iconLabel, iconName, orderedNames, searchIcons } from "../icons/catalogue.ts";
import { useCatalogue } from "../icons/icon-catalogue.ts";
import { NamedIcon } from "../icons/ProjectIcons.tsx";
import { pressed } from "../shortcuts/registry.ts";
import { ColorSwatches } from "./ColorSwatches.tsx";
import { Tooltip } from "./Tooltip.tsx";
import { usePanelPlacement } from "./use-popover.ts";

/** Icons per row of the grid, for the vertical arrows and the rows drawn. */
export const ICON_COLUMNS = 8;
/** A row's height in px: a cell (`--size-control`, 28) and the grid's gap (2), as the CSS lays it. */
const ROW = 30;
/** Rows on screen at once, and the rows drawn past each end of them while scrolling. */
const VISIBLE_ROWS = 7;
const SPARE_ROWS = 2;

interface Props {
  /** The icon worn now, a Keyline name (or one of the first twelve project names). */
  icon: string;
  /** What to draw when `icon` is not in the catalogue. */
  fallback: string;
  /** What it is the icon of, for the button's name: "Project icon", "View icon". */
  label: string;
  onPick: (icon: string) => void;
  /** The hue the icon is drawn in, or `null`. */
  color: string | null;
  onColor: (color: string | null) => void;
}

/**
 * An icon button that opens every Keyline icon (`catalogue.ts`): color swatches, then a search
 * field over a grid. The focus starts in the field; the arrows walk the grid, `Enter` picks, `Esc` closes. Only the rows
 * in sight are drawn, so the whole catalogue opens at once.
 */
export function IconPicker({ icon, fallback, label, onPick, color, onColor }: Props) {
  const [open, setOpen] = useState(false);
  const button = useRef<HTMLButtonElement>(null);
  const current = iconName(icon);
  const name = `${label}: ${iconLabel(current)}`;

  const close = (refocus: boolean) => {
    setOpen(false);
    if (refocus) button.current?.focus();
  };

  return (
    <div
      className="icon-picker"
      onBlur={(e) => {
        if (open && !e.currentTarget.contains(e.relatedTarget)) close(false);
      }}
    >
      <Tooltip label={name}>
        {(trigger) => (
          <button
            ref={button}
            type="button"
            className="icon-button hoverable icon-picker-button"
            aria-label={name}
            aria-haspopup="dialog"
            aria-expanded={open}
            onClick={() => (open ? close(true) : setOpen(true))}
            {...trigger}
          >
            <NamedIcon name={icon} fallback={fallback} color={color} />
          </button>
        )}
      </Tooltip>
      {open && (
        <IconPanel
          button={button}
          current={current}
          label={label}
          color={color}
          onColor={onColor}
          onPick={(picked) => {
            onPick(picked);
            close(true);
          }}
          onClose={() => close(true)}
        />
      )}
    </div>
  );
}

function IconPanel({ button, current, label, color, onColor, onPick, onClose }: {
  button: RefObject<HTMLButtonElement | null>;
  color: string | null;
  onColor: (color: string | null) => void;
  current: string;
  label: string;
  onPick: (icon: string) => void;
  onClose: () => void;
}) {
  const catalogue = useCatalogue();
  const [query, setQuery] = useState("");
  const ordered = useMemo(() => (catalogue === null ? [] : orderedNames(catalogue)), [catalogue]);
  const shown = useMemo(() => searchIcons(ordered, query), [ordered, query]);
  const [at, setAt] = useState(0);
  const [scrollTop, setScrollTop] = useState(0);
  const field = useRef<HTMLInputElement>(null);
  const scroller = useRef<HTMLDivElement>(null);
  const gridId = useId();

  // Opening starts on the icon worn now; a new search starts on its best match.
  const [startedFor, setStartedFor] = useState<readonly string[] | null>(null);
  if (startedFor !== shown) {
    setStartedFor(shown);
    const worn = query.trim() === "" ? shown.indexOf(current) : -1;
    setAt(Math.max(worn, 0));
  }

  const panel = useRef<HTMLDivElement>(null);
  usePanelPlacement(true, button, panel, "start");

  useLayoutEffect(() => field.current?.focus(), []);

  // The active icon stays in sight as the arrows move it.
  useLayoutEffect(() => {
    const box = scroller.current;
    if (box === null) return;
    const top = Math.floor(at / ICON_COLUMNS) * ROW;
    if (top < box.scrollTop) box.scrollTop = top;
    else if (top + ROW > box.scrollTop + box.clientHeight) box.scrollTop = top + ROW - box.clientHeight;
  }, [at]);

  const move = (to: number) => {
    if (shown.length > 0) setAt(Math.min(Math.max(to, 0), shown.length - 1));
  };
  const onKey = (e: KeyboardEvent) => {
    if (pressed(e, "grid.right")) {
      e.preventDefault();
      move(at + 1);
    } else if (pressed(e, "grid.left")) {
      e.preventDefault();
      move(at - 1);
    } else if (pressed(e, "grid.down")) {
      e.preventDefault();
      move(at + ICON_COLUMNS);
    } else if (pressed(e, "grid.up")) {
      e.preventDefault();
      move(at - ICON_COLUMNS);
    } else if (pressed(e, "menu.choose")) {
      e.preventDefault();
      e.stopPropagation();
      const picked = shown[at];
      if (picked !== undefined) onPick(picked);
    } else if (pressed(e, "dialog.cancel")) {
      e.preventDefault();
      e.stopPropagation();
      onClose();
    }
  };

  const rows = Math.ceil(shown.length / ICON_COLUMNS);
  const first = Math.max(Math.floor(scrollTop / ROW) - SPARE_ROWS, 0);
  const last = Math.min(first + VISIBLE_ROWS + SPARE_ROWS * 2, rows);
  const cells = shown.slice(first * ICON_COLUMNS, last * ICON_COLUMNS);
  const active = shown[at];
  const optionId = (index: number) => `${gridId}-${index}`;

  return (
    <div
      ref={panel}
      className="icon-picker-panel surface"
      role="dialog"
      aria-label={`Choose the ${label.toLowerCase()}`}
      onKeyDown={(e) => {
        // From the swatches: the search field takes its own `Esc` first.
        if (!pressed(e, "dialog.cancel")) return;
        e.preventDefault();
        e.stopPropagation();
        onClose();
      }}
    >
      <ColorSwatches color={color} onColor={onColor} />
      <input
        ref={field}
        className="field icon-picker-search"
        type="search"
        role="combobox"
        aria-label="Find an icon"
        aria-expanded="true"
        aria-controls={gridId}
        aria-activedescendant={active === undefined ? undefined : optionId(at)}
        placeholder="Find an icon…"
        value={query}
        onChange={(e) => setQuery(e.target.value)}
        onKeyDown={onKey}
      />
      <div
        ref={scroller}
        className="icon-picker-scroller"
        onScroll={(e) => setScrollTop(e.currentTarget.scrollTop)}
      >
        {catalogue !== null && shown.length === 0 ? (
          // eslint-disable-next-line pard/empty-state -- an inline note under a search field, not a screen
          <p className="secondary icon-picker-none">No icon matches.</p>
        ) : (
          <div
            id={gridId}
            className="icon-picker-grid"
            role="listbox"
            aria-label="Icons"
            aria-busy={catalogue === null || undefined}
            style={{ height: rows * ROW }}
          >
            <div className="icon-picker-rows" style={{ transform: `translateY(${first * ROW}px)` }}>
              {cells.map((name, offset) => {
                const index = first * ICON_COLUMNS + offset;
                return (
                  <div
                    key={name}
                    id={optionId(index)}
                    role="option"
                    aria-selected={name === current}
                    aria-label={iconLabel(name)}
                    className={`icon-button hoverable icon-picker-cell${index === at ? " active" : ""}${name === current ? " chosen" : ""}`}
                    onMouseEnter={() => setAt(index)}
                    onMouseDown={(e) => e.preventDefault()}
                    onClick={() => onPick(name)}
                  >
                    <NamedIcon name={name} fallback={name} />
                  </div>
                );
              })}
            </div>
          </div>
        )}
      </div>
      <span className="icon-picker-name secondary" aria-live="polite">
        {active === undefined ? "" : iconLabel(active)}
      </span>
    </div>
  );
}
