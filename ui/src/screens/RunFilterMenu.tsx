import { useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { pressed } from "../shortcuts/registry.ts";
import { Select } from "./Select.tsx";
import { usePresence } from "./use-presence.ts";
import {
  activeFilterCount,
  NO_RUN_FILTERS,
  RUN_STATUS_FILTERS,
  type RunFacets,
  type RunFilters,
  type RunStatusFilter,
} from "./actions.ts";
import type { ActionsWorkflow } from "../store/store.ts";

interface Props {
  filters: RunFilters;
  facets: RunFacets;
  workflows: readonly ActionsWorkflow[];
  onChange: (patch: Partial<RunFilters>) => void;
}

/**
 * The run list's five filters behind one `Filter` button, so the toolbar stays on one line in a
 * narrow window. The button shows how many filters are on; the popover holds one <Select> per
 * filter, each reachable with `Tab`. `Enter`, `Space` or `↓` open it, `Esc` closes it.
 */
export function RunFilterMenu({ filters, facets, workflows, onChange }: Props) {
  const [open, setOpen] = useState(false);
  const button = useRef<HTMLButtonElement>(null);
  const panel = useRef<HTMLDivElement>(null);
  const present = usePresence(open, panel);
  const count = activeFilterCount(filters);

  const close = (refocus: boolean) => {
    setOpen(false);
    if (refocus) button.current?.focus();
  };

  // Opening moves the focus to the first filter.
  useLayoutEffect(() => {
    if (open) panel.current?.querySelector<HTMLElement>("button.select")?.focus();
  }, [open]);

  // A press outside closes it; the lists of its own selects live in <body> and are inside.
  useLayoutEffect(() => {
    if (!open) return;
    const outside = (e: PointerEvent) => {
      if (!(e.target instanceof Element)) return;
      if (button.current?.contains(e.target) || panel.current?.contains(e.target) || e.target.closest(".select-menu")) return;
      setOpen(false);
    };
    window.addEventListener("pointerdown", outside, true);
    return () => window.removeEventListener("pointerdown", outside, true);
  }, [open]);

  const onPanelKey = (e: KeyboardEvent) => {
    // A select with its list open takes `Esc` itself and stops it before it gets here.
    if (pressed(e, "menu.close") && !pressed(e, "dialog.next", "dialog.previous")) {
      e.preventDefault();
      e.stopPropagation();
      close(true);
    }
  };

  return (
    <div
      className="actions-filter-menu"
      // Tabbing out of the last filter (or back out of the button) leaves it.
      onBlur={(e) => {
        if (open && e.relatedTarget instanceof Node && !e.currentTarget.contains(e.relatedTarget)) setOpen(false);
      }}
    >
      <button
        ref={button}
        type="button"
        className="button secondary actions-small-button"
        aria-haspopup="true"
        aria-expanded={open}
        aria-label={count > 0 ? `Filter, ${count} on` : "Filter"}
        onClick={() => setOpen((o) => !o)}
        onKeyDown={(e) => {
          if (pressed(e, "menu.down") && !open) {
            e.preventDefault();
            e.stopPropagation();
            setOpen(true);
          }
        }}
      >
        Filter
        {count > 0 && <span className="actions-filter-count num">{count}</span>}
      </button>
      {present && (
        <div
          ref={panel}
          className="menu surface actions-filter-panel"
          data-state={open ? "open" : "closed"}
          inert={!open}
          role="group"
          aria-label="Filters"
          onKeyDown={onPanelKey}
        >
          <Field label="Workflow">
            <Select
              aria-label="Workflow"
              value={filters.workflowId ?? ""}
              onChange={(value) => onChange({ workflowId: value || null })}
              options={[
                { value: "", label: "All workflows" },
                ...workflows.map((w) => ({ value: w.id, label: w.dispatchable ? `${w.name} · manual` : w.name })),
              ]}
            />
          </Field>
          <Field label="Event">
            <Select
              aria-label="Event"
              value={filters.event ?? ""}
              onChange={(value) => onChange({ event: value || null })}
              options={[{ value: "", label: "All events" }, ...facets.events.map((v) => ({ value: v, label: v }))]}
            />
          </Field>
          <Field label="Status">
            <Select
              aria-label="Status"
              value={filters.status ?? ""}
              onChange={(value) => onChange({ status: (value || null) as RunStatusFilter | null })}
              options={[{ value: "", label: "All statuses" }, ...RUN_STATUS_FILTERS]}
            />
          </Field>
          <Field label="Branch">
            <Select
              aria-label="Branch"
              value={filters.branch ?? ""}
              onChange={(value) => onChange({ branch: value || null })}
              options={[{ value: "", label: "All branches" }, ...facets.branches.map((v) => ({ value: v, label: v }))]}
            />
          </Field>
          <Field label="Actor">
            <Select
              aria-label="Actor"
              value={filters.actor ?? ""}
              onChange={(value) => onChange({ actor: value || null })}
              options={[{ value: "", label: "All actors" }, ...facets.actors.map((v) => ({ value: v, label: v }))]}
            />
          </Field>
          <button
            type="button"
            className="button tertiary actions-filter-clear"
            disabled={count === 0}
            onClick={() => onChange(NO_RUN_FILTERS)}
          >
            Clear filters
          </button>
        </div>
      )}
    </div>
  );
}

function Field({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="actions-filter-field">
      <span className="actions-filter-label" aria-hidden="true">
        {label}
      </span>
      {children}
    </div>
  );
}
