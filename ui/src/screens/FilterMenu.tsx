import "./FilterMenu.css";
import { useLayoutEffect, useRef, useState } from "react";
import { CloseIcon, FilterIcon } from "../icons/NavIcons.tsx";
import { pressed } from "../shortcuts/registry.ts";
import { Select } from "./Select.tsx";
import { Tooltip } from "./Tooltip.tsx";
import { usePanelPlacement, usePopoverDismiss } from "./use-popover.ts";
import { usePresence } from "./use-presence.ts";

/** The menu's "no filter" value: a filter's value can be any text, but not this. */
const ANY = "\u0000any";

/** One filter of the menu: a <Select> in the popover, and a chip (`FilterChips`) while it is on. */
export interface MenuField {
  id: string;
  /** Its heading in the popover: "Label". */
  label: string;
  /** The select's accessible name: "Filter by label". */
  name: string;
  /** The value chosen, `null` for none. */
  value: string | null;
  /** What "no filter" reads: "Any label", "All repositories". */
  any: string;
  options: readonly { value: string; label: string }[];
  /** What its chip says while it is on ("Label: bug"); `null` when it is off. */
  chip: string | null;
}

interface Props {
  fields: readonly MenuField[];
  onSet: (id: string, value: string | null) => void;
  onClear: () => void;
  /** Opens the menu on one field (the command palette's "Filter by …"); a new `nonce` each time. */
  request?: { field: string; nonce: number } | null;
}

/**
 * A list's filters behind one icon (owner, 2026-12-19: a row of menus was too much), on the issue
 * list and the Pull requests page. The button counts the filters that are on; `FilterChips` shows
 * each one as a chip that takes it off. The popover holds one <Select> per filter, reached with
 * `Tab`; `Enter`, `Space` or `↓` open it, `Esc` closes it.
 */
export function FilterMenu({ fields, onSet, onClear, request = null }: Props) {
  const [open, setOpen] = useState(false);
  /** The field to start on when it opens; `null` is the first. */
  const [focusField, setFocusField] = useState<string | null>(null);
  const button = useRef<HTMLButtonElement>(null);
  const root = useRef<HTMLDivElement>(null);
  const panel = useRef<HTMLDivElement>(null);
  const present = usePresence(open, panel);
  const count = fields.filter((f) => f.chip !== null).length;

  const close = (refocus: boolean) => {
    setOpen(false);
    if (refocus) button.current?.focus();
  };
  const { rootProps, escape } = usePopoverDismiss({ open, root, close, closeOnBlur: true });
  usePanelPlacement(open, button, panel);

  const [seen, setSeen] = useState(request?.nonce ?? null);
  if (request !== null && request.nonce !== seen) {
    setSeen(request.nonce);
    setOpen(true);
    setFocusField(request.field);
  }

  // Opening moves the focus to the first filter, or to the one asked for.
  useLayoutEffect(() => {
    if (!open) return;
    const wanted = fields.find((f) => f.id === focusField)?.name ?? null;
    const selects = [...(panel.current?.querySelectorAll<HTMLElement>("button.select") ?? [])];
    (selects.find((s) => s.getAttribute("aria-label") === wanted) ?? selects[0])?.focus();
    // Only a new opening or a new request moves the focus, not a change of the fields.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open, focusField, seen]);

  const show = () => {
    setFocusField(null);
    setOpen(true);
  };

  return (
    <div ref={root} className="filter-pop" {...rootProps}>
      <Tooltip label="Filter">
        {(trigger) => (
          <button
            ref={button}
            type="button"
            className="icon-button hoverable bar-icon-button filter-pop-button"
            aria-haspopup="true"
            aria-expanded={open}
            aria-label={count > 0 ? `Filter, ${count} on` : "Filter"}
            onClick={() => (open ? setOpen(false) : show())}
            onKeyDown={(e) => {
              if (pressed(e, "menu.down") && !open) {
                e.preventDefault();
                e.stopPropagation();
                show();
              }
            }}
            {...trigger}
          >
            <FilterIcon />
            {count > 0 && <span className="filter-pop-count num">{count}</span>}
          </button>
        )}
      </Tooltip>
      {present && (
        <div
          ref={panel}
          className="menu surface filter-pop-panel"
          data-state={open ? "open" : "closed"}
          inert={!open}
          role="group"
          aria-label="Filters"
          onKeyDown={(e) => escape(e)}
        >
          {fields.map((field) => (
            <div key={field.id} className="filter-pop-field">
              <span className="filter-pop-label" aria-hidden="true">
                {field.label}
              </span>
              <Select
                aria-label={field.name}
                value={field.value ?? ANY}
                onChange={(value) => onSet(field.id, value === ANY ? null : value)}
                options={[{ value: ANY, label: field.any }, ...field.options]}
              />
            </div>
          ))}
          <button type="button" className="button tertiary filter-pop-clear" disabled={count === 0} onClick={onClear}>
            Clear filters
          </button>
        </div>
      )}
    </div>
  );
}

/** One chip per filter that is on; pressing it takes the filter off. */
export function FilterChips({ fields, onSet }: Pick<Props, "fields" | "onSet">) {
  return fields
    .filter((field) => field.chip !== null)
    .map((field) => (
      <Tooltip key={field.id} label={`Remove ${field.label.toLowerCase()} filter`}>
        {(trigger) => (
          <button
            type="button"
            className="pill filter-chip"
            aria-label={`Remove filter ${field.chip ?? ""}`}
            onClick={() => onSet(field.id, null)}
            {...trigger}
          >
            <span className="pill-text">{field.chip}</span>
            <CloseIcon />
          </button>
        )}
      </Tooltip>
    ));
}
