import "./IconPicker.css";
import { useId, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent, type ReactNode, type RefObject } from "react";
import { iconLabel, iconName, orderedNames, searchIcons } from "../icons/catalogue.ts";
import { useCatalogue } from "../icons/icon-catalogue.ts";
import { iconSections, pickerRows, stepIcon, type PickerRow } from "../icons/icon-sections.ts";
import { NamedIcon } from "../icons/ProjectIcons.tsx";
import { pressed } from "../shortcuts/registry.ts";
import { ColorSwatches } from "./ColorSwatches.tsx";
import { Tooltip } from "./Tooltip.tsx";
import { usePanelPlacement } from "./use-popover.ts";

/** Icons per row of the grid, for the vertical arrows and the rows drawn. */
export const ICON_COLUMNS = 8;
/** A row's height in px: a cell (`--size-control`, 28) and the grid's gap (2), as the CSS lays it. */
const ROW = 30;
/** A heading row's height in px: `.icon-picker-heading` in the CSS. */
const HEADING = 24;
/** The height of the rows on screen (`.icon-picker-scroller`), and the rows drawn past each end. */
const VIEW = 7 * ROW;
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
 * field over a grid. The focus starts in the field; the arrows walk the grid, `Enter` picks, `Esc`
 * closes. With nothing typed the grid is in sections under headings; a search is one flat grid,
 * best match first. Only the rows in sight are drawn, so the whole catalogue opens at once.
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
  const sections = useMemo(() => (catalogue === null ? [] : iconSections(catalogue)), [catalogue]);
  // The rows drawn, and the icons in them by flat index: a suggested icon is there twice.
  const { rows, shown } = useMemo(() => {
    const searching = query.trim() !== "";
    const found = searching ? searchIcons(ordered, query) : sections.flatMap((section) => section.icons);
    const laid = pickerRows(searching ? [{ label: "", icons: found }] : sections, ICON_COLUMNS);
    return { rows: searching ? laid.filter((row) => row.kind === "icons") : laid, shown: found };
  }, [ordered, sections, query]);
  // Where each row starts, and after the last one the height of them all.
  const tops = useMemo(() => {
    const at = [0];
    for (const row of rows) at.push((at[at.length - 1] ?? 0) + (row.kind === "heading" ? HEADING : ROW));
    return at;
  }, [rows]);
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

  // The active icon stays in sight as the arrows move it, with its heading when it is just above.
  useLayoutEffect(() => {
    const box = scroller.current;
    if (box === null) return;
    const line = rows.findIndex((row) => row.kind === "icons" && at >= row.start && at < row.start + row.icons.length);
    if (line === -1) return;
    const top = tops[line] ?? 0;
    const bottom = tops[line + 1] ?? 0;
    // Only a row out of sight brings its heading: a hover on a row in sight must not move the grid.
    if (top < box.scrollTop) box.scrollTop = tops[rows[line - 1]?.kind === "heading" ? line - 1 : line] ?? top;
    else if (bottom > box.scrollTop + box.clientHeight) box.scrollTop = bottom - box.clientHeight;
  }, [at, rows, tops]);

  const onKey = (e: KeyboardEvent) => {
    const arrow = (["right", "left", "down", "up"] as const).find((way) => pressed(e, `grid.${way}`));
    if (arrow !== undefined) {
      e.preventDefault();
      setAt(stepIcon(rows, at, arrow));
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

  // The rows that reach into sight, and the spare ones past each end.
  const past = (y: number) => {
    const index = tops.findIndex((top) => top > y);
    return index === -1 ? rows.length : index - 1;
  };
  const first = Math.max(past(scrollTop) - SPARE_ROWS, 0);
  const last = Math.min(past(scrollTop + VIEW - 1) + 1 + SPARE_ROWS, rows.length);
  const active = shown[at];
  const optionId = (index: number) => `${gridId}-${index}`;
  const cell = (name: string, index: number) => (
    <div
      key={index}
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
  const line = (row: Extract<PickerRow, { kind: "icons" }>) => (
    <div key={row.start} className="icon-picker-row" role="presentation">
      {row.icons.map((name, offset) => cell(name, row.start + offset))}
    </div>
  );

  // The rows drawn, gathered under their section: each is a `group` named by its label, whether or
  // not its heading row is among them.
  const drawn: { section: string | null; children: ReactNode[] }[] = [];
  let section: string | null = null;
  rows.slice(0, last).forEach((row, index) => {
    if (row.kind === "heading") section = row.label;
    if (index < first) return;
    let group = drawn[drawn.length - 1];
    if (group === undefined || group.section !== section) drawn.push((group = { section, children: [] }));
    group.children.push(
      row.kind === "heading" ? (
        <div key="heading" className="icon-picker-heading" role="presentation">{row.label}</div>
      ) : (
        line(row)
      ),
    );
  });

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
            // A press on a heading or between cells leaves the focus, and so the picker, where it is.
            onMouseDown={(e) => e.preventDefault()}
            style={{ height: tops[rows.length] }}
          >
            <div className="icon-picker-rows" role="presentation" style={{ transform: `translateY(${tops[first] ?? 0}px)` }}>
              {drawn.map((group) =>
                group.section === null ? (
                  group.children
                ) : (
                  <div key={group.section} role="group" aria-label={group.section}>
                    {group.children}
                  </div>
                ),
              )}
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
