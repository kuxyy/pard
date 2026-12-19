import { useCallback, useLayoutEffect, useState } from "react";
import type { InitialReadView } from "../ipc/bindings.ts";
import { InfoIcon } from "../icons/NavIcons.tsx";
import { InitialRead } from "./InitialRead.tsx";
import { initialReadRunning, overallReadPercent } from "./initial-read.ts";
import { Floating } from "./Tooltip.tsx";
import { useTooltip } from "./use-tooltip.ts";
import { pressed } from "../shortcuts/registry.ts";

/** The `i` at the bottom of the sidebar: what is synced and how the sync is doing. */
export function SyncInfoButton({ lines, problem, failures }: {
  lines: readonly string[];
  /** Why the local copy could not be read. */
  problem: string | null;
  failures: readonly string[];
}) {
  const { id, anchor, trigger } = useTooltip();
  const failed = problem !== null || failures.length > 0;
  return (
    <>
      <button type="button" className={`icon-button hoverable${failed ? " failed" : ""}`} aria-label="Sync status" {...trigger}>
        <InfoIcon />
      </button>
      {anchor !== null && (
        <Floating anchor={anchor} side="right" id={id} className="popover" role="tooltip">
          {lines.map((line) => (
            <p key={line}>{line}</p>
          ))}
          {problem !== null && <p className="problem">{problem}</p>}
          {failures.length > 0 && (
            <ul className="failures" aria-label="Failed reads">
              {failures.map((failure) => (
                <li key={failure} className="problem">
                  {failure}
                </li>
              ))}
            </ul>
          )}
        </Floating>
      )}
    </>
  );
}

/**
 * While the first read runs: a ring filling with its overall share. Hover or focus shows each
 * scope over the page; a click keeps it open until Esc or a click outside.
 */
export function ReadProgressButton({ reads }: { reads: InitialReadView[] }) {
  return initialReadRunning(reads) ? <ReadProgress reads={reads} /> : null;
}

function ReadProgress({ reads }: { reads: InitialReadView[] }) {
  const { id, anchor: hovered, trigger, hide } = useTooltip();
  const [pinned, setPinned] = useState<HTMLElement | null>(null);
  const anchor = pinned ?? hovered;
  const percent = overallReadPercent(reads);
  const close = useCallback(() => {
    setPinned(null);
    hide();
  }, [hide]);

  useLayoutEffect(() => {
    if (pinned === null) return;
    // This Esc closes the popover only, not what is open on the page under it.
    const onKey = (e: KeyboardEvent) => {
      if (!pressed(e, "dialog.cancel")) return;
      e.preventDefault();
      e.stopImmediatePropagation();
      close();
    };
    const onPointer = (e: PointerEvent) => {
      const target = e.target instanceof Node ? e.target : null;
      if (!pinned.contains(target) && !document.getElementById(id)?.contains(target)) close();
    };
    window.addEventListener("keydown", onKey, true);
    window.addEventListener("pointerdown", onPointer, true);
    return () => {
      window.removeEventListener("keydown", onKey, true);
      window.removeEventListener("pointerdown", onPointer, true);
    };
  }, [pinned, id, close]);

  return (
    <>
      <button
        type="button"
        className="icon-button hoverable"
        aria-label={percent === null ? "Initial read in progress" : `Initial read: ${percent}%`}
        aria-expanded={anchor !== null}
        {...trigger}
        aria-describedby={undefined}
        aria-controls={anchor === null ? undefined : id}
        onClick={(e) => {
          if (pinned === null) setPinned(e.currentTarget);
          else close();
        }}
      >
        <svg
          className={`read-ring${percent === null ? " unknown" : ""}`}
          width="16"
          height="16"
          viewBox="0 0 16 16"
          fill="none"
          aria-hidden="true"
        >
          <circle className="read-ring-track" cx="8" cy="8" r="6" />
          <circle className="read-ring-arc" cx="8" cy="8" r="6" pathLength="100" strokeDasharray={`${percent ?? 25} 100`} />
        </svg>
      </button>
      {anchor !== null && (
        <Floating anchor={anchor} side="top" id={id} className="popover" role="dialog" aria-label="Reading progress">
          <InitialRead reads={reads} />
        </Floating>
      )}
    </>
  );
}
