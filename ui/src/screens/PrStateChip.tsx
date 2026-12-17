import { CheckIcon } from "../icons/CheckIcon.tsx";
import { PrStateIcon } from "../icons/GitHubIcons.tsx";
import { PrStateGlyph } from "../icons/PrStateIcons.tsx";
import { Tooltip } from "./Tooltip.tsx";
import type { PrStateSummary, PrStateView } from "./pr-state.ts";
import "./PrStateChip.css";

/** The drawing of a state: a check icon, the draft pull request icon, or one of the glyphs. */
export function PrStateDrawing({ view }: { view: PrStateView }) {
  if (view.icon === "check") return <CheckIcon tone={view.tone} />;
  if (view.icon === "draft") return <PrStateIcon state="draft" className="pr-state-glyph muted" />;
  return <PrStateGlyph kind={view.icon} className={`pr-state-glyph ${view.tone}`} />;
}

function ChipBody({ summary }: { summary: PrStateSummary }) {
  return (
    <>
      <PrStateDrawing view={summary.view} />
      <span className="pill-text">{summary.view.label}</span>
      {summary.more > 0 && <span className="pill-text pr-state-chip-more">+{summary.more}</span>}
    </>
  );
}

/**
 * What an issue's open pull request waits for, in one pill (docs/design.md › Pull request state).
 * With `onOpen` it opens the pull request, on its checks when they failed; it is not a tab stop,
 * since the issue's detail reaches the same place by keyboard. Without `onOpen` it only says the
 * state.
 */
export function PrStateChip({
  summary,
  onOpen,
}: {
  summary: PrStateSummary;
  onOpen?: (key: string, checks: boolean) => void;
}) {
  const data = { "data-pr-state": summary.lead.group, "data-icon": summary.view.icon, "data-tone": summary.view.tone };
  return (
    <Tooltip lines={summary.lines.map((label) => ({ label }))}>
      {(trigger) =>
        onOpen === undefined ? (
          <span className="pill pr-state-chip" data-own-hint {...data} {...trigger}>
            <ChipBody summary={summary} />
          </span>
        ) : (
          <button
            type="button"
            tabIndex={-1}
            className="pill pr-state-chip"
            data-own-hint
            {...data}
            {...trigger}
            onClick={() => onOpen(summary.lead.key, summary.opensOnChecks)}
          >
            <ChipBody summary={summary} />
          </button>
        )
      }
    </Tooltip>
  );
}
