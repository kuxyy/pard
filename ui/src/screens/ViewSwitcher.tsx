import { useLayoutEffect, useRef, useState, type ComponentType, type KeyboardEvent } from "react";
import type { PriorityIconsView } from "../ipc/bindings.ts";
import { PriorityIcon } from "../icons/PriorityIcon.tsx";
import { BoardViewIcon, ListViewIcon, SplitViewIcon, TimelineViewIcon } from "../icons/GitHubIcons.tsx";
import type { Jump } from "../shortcuts/go.ts";
import { chips, pressed, type ShortcutId } from "../shortcuts/registry.ts";
import { Tooltip } from "./Tooltip.tsx";
import { usePanelPlacement, usePopoverDismiss } from "./use-popover.ts";
import { usePresence } from "./use-presence.ts";
import "./ViewSwitcher.css";

/**
 * The ways to look at a set of issues, in the order the switch shows them. Adding a view is one
 * entry here (an id, a label, an icon, what its tooltip says and the key that goes to it) plus the
 * screen part that draws it; the switch, its accessible names and its look follow from this list.
 */
export const VIEWS = [
  { id: "list", label: "List", hint: "Issues in groups, one row each", go: "go.list", Icon: ListViewIcon },
  { id: "board", label: "Board", hint: "A column per status", go: "go.board", Icon: BoardViewIcon },
  { id: "timeline", label: "Timeline", hint: "Issues on their milestone's due date", go: "go.timeline", Icon: TimelineViewIcon },
  { id: "split", label: "Split", hint: "The list beside the issue open", go: "go.split", Icon: SplitViewIcon },
] as const satisfies readonly {
  id: string;
  label: string;
  hint: string;
  go: ShortcutId;
  Icon: ComponentType<{ className?: string }>;
}[];

export type ViewId = (typeof VIEWS)[number]["id"];

/** The view a `G` jump shows: its own for the three that are views, the list for every other screen. */
export function viewOfJump(to: Jump): ViewId {
  return to === "board" || to === "timeline" || to === "split" ? to : "list";
}

interface Props {
  view: ViewId;
  onChange: (view: ViewId) => void;
  /** The priority icon style (the old Display menu, folded in here on 2026-12-20, owner). */
  priorityIcons: PriorityIconsView;
  onPriorityIcons: (icons: PriorityIconsView) => void;
}

const STYLES: readonly { value: PriorityIconsView; label: string }[] = [
  { value: "Lines", label: "Lines" },
  { value: "Bars", label: "Bars" },
];

/** The menu's stops, in order: the four views, then the two halves of the priority icons row. */
type Stop = { kind: "view"; id: ViewId } | { kind: "style"; value: PriorityIconsView };
const STOPS: readonly Stop[] = [
  ...VIEWS.map((v): Stop => ({ kind: "view", id: v.id })),
  ...STYLES.map((s): Stop => ({ kind: "style", value: s.value })),
];
const FIRST_STYLE = VIEWS.length;

/**
 * The one view switch of All issues and of every pard project's page (ADR-0013): an icon button that
 * wears the view on screen and opens a menu of the four (owner, 2026-12-20: one button, at the
 * right of the bar). Under them, one row split in two holds how the list looks, the priority
 * icons as Lines or Bars (what the Display button held). `↑`/`↓` move by row, `←`/`→` between
 * the two halves, `Enter` or `Space` pick and close, `Esc` closes; the button's tooltip names
 * each view's `G` key.
 */
export function ViewSwitcher({ view, onChange, priorityIcons, onPriorityIcons }: Props) {
  const [open, setOpen] = useState(false);
  const [at, setAt] = useState(0);
  const button = useRef<HTMLButtonElement>(null);
  const root = useRef<HTMLDivElement>(null);
  const menu = useRef<HTMLDivElement>(null);
  const present = usePresence(open, menu);
  const current = VIEWS.find((v) => v.id === view) ?? VIEWS[0];

  const show = () => {
    setAt(Math.max(0, VIEWS.findIndex((v) => v.id === view)));
    setOpen(true);
  };
  const close = () => {
    setOpen(false);
    button.current?.focus();
  };
  const choose = (stop: Stop) => {
    close();
    if (stop.kind === "view" && stop.id !== view) onChange(stop.id);
    if (stop.kind === "style" && stop.value !== priorityIcons) onPriorityIcons(stop.value);
  };

  usePanelPlacement(open, button, menu);

  useLayoutEffect(() => {
    if (open) menu.current?.querySelectorAll<HTMLElement>("[role=menuitemradio]")[at]?.focus();
  }, [open, at]);

  const { escape } = usePopoverDismiss({ open, root, close: (refocus) => (refocus ? close() : setOpen(false)) });

  /** The style the row's keys land on: the chosen one. */
  const styleStop = FIRST_STYLE + Math.max(0, STYLES.findIndex((s) => s.value === priorityIcons));

  const onMenuKey = (e: KeyboardEvent) => {
    e.stopPropagation();
    if (pressed(e, "menu.down")) {
      e.preventDefault();
      // The split row is one row: down from the last view lands on it, down from it wraps.
      setAt((n) => (n >= FIRST_STYLE ? 0 : n === FIRST_STYLE - 1 ? styleStop : n + 1));
    } else if (pressed(e, "menu.up")) {
      e.preventDefault();
      setAt((n) => (n >= FIRST_STYLE ? FIRST_STYLE - 1 : n === 0 ? styleStop : n - 1));
    } else if (pressed(e, "menu.into", "menu.outOf")) {
      e.preventDefault();
      // Across the split row, between its two halves.
      setAt((n) => (n >= FIRST_STYLE ? FIRST_STYLE + ((n - FIRST_STYLE + 1) % STYLES.length) : n));
    } else if (pressed(e, "menu.choose", "menu.toggle")) {
      e.preventDefault();
      const stop = STOPS[at];
      if (stop) choose(stop);
    } else {
      escape(e);
    }
  };

  const Current = current.Icon;
  return (
    <div ref={root} className="display view-menu">
      <Tooltip lines={[{ label: `View: ${current.label}` }, ...VIEWS.map((v) => ({ label: v.label, keys: chips(v.go) }))]}>
        {(trigger) => (
          <button
            ref={button}
            type="button"
            className="icon-button hoverable bar-icon-button view-menu-button"
            aria-label={`View: ${current.label}`}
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
            {...trigger}
          >
            <Current className="view-switch-icon" />
          </button>
        )}
      </Tooltip>
      {present && (
        <div
          ref={menu}
          className="menu surface view-menu-panel"
          data-state={open ? "open" : "closed"}
          aria-hidden={!open || undefined}
          role="menu"
          aria-label="View"
          onKeyDown={onMenuKey}
        >
          <div role="group" aria-label="Layout">
            {VIEWS.map(({ id, label, hint, Icon }, index) => (
              <div
                key={id}
                role="menuitemradio"
                aria-checked={id === view}
                aria-description={hint}
                tabIndex={index === at ? 0 : -1}
                className={index === at ? "option active" : "option"}
                onMouseEnter={() => setAt(index)}
                onClick={() => choose({ kind: "view", id })}
              >
                <Icon className="view-switch-icon" />
                <span className="option-label">{label}</span>
                <span className="spacer" />
                {id === view && <span className="menu-check" aria-hidden="true" />}
              </div>
            ))}
          </div>
          <div className="menu-separator" role="separator" />
          <div className="menu-heading" id="view-menu-priority">
            Priority icons
          </div>
          <div className="view-menu-split" role="group" aria-labelledby="view-menu-priority">
            {STYLES.map((style, n) => {
              const index = FIRST_STYLE + n;
              const chosen = style.value === priorityIcons;
              return (
                <div
                  key={style.value}
                  role="menuitemradio"
                  aria-checked={chosen}
                  tabIndex={index === at ? 0 : -1}
                  className={`option view-menu-half${index === at ? " active" : ""}${chosen ? " chosen" : ""}`}
                  onMouseEnter={() => setAt(index)}
                  onClick={() => choose({ kind: "style", value: style.value })}
                >
                  <span className="menu-icons" aria-hidden="true">
                    <PriorityIcon level="high" style={style.value} />
                    <PriorityIcon level="urgent" style={style.value} />
                  </span>
                  <span className="option-label">{style.label}</span>
                </div>
              );
            })}
          </div>
        </div>
      )}
    </div>
  );
}
