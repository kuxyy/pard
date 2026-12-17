import { CheckIcon } from "../icons/CheckIcon.tsx";
import { PrStateIcon } from "../icons/GitHubIcons.tsx";
import { PrStateGlyph } from "../icons/PrStateIcons.tsx";
import { Tooltip } from "./Tooltip.tsx";
import type { CheckTone } from "./pr-list.ts";
import type { PrStateSummary, PrStateView } from "./pr-state.ts";
import "./PrStateChip.css";

/** The drawing of a state: a check icon, the draft pull request icon, or one of the glyphs. */
export function PrStateDrawing({ view }: { view: PrStateView }) {
  if (view.icon === "check") return <CheckIcon tone={view.tone as CheckTone} />;
  if (view.icon === "draft") return <PrStateIcon state="draft" className="pr-state-glyph muted" />;
  return <PrStateGlyph kind={view.icon} className={`pr-state-glyph ${view.tone}`} />;
}

/**
 * What an issue's open pull request waits for, in one pill (docs/design.md › Pull request state).
 * With `onOpen` it opens the pull request, on its checks when they failed, without selecting or
 * opening the issue; it is not a tab stop, since the issue's detail reaches the same place by
 * keyboard. Without `onOpen` it only says the state.
 */
export function PrStateChip({
  summary,
  onOpen,
}: {
  summary: PrStateSummary;
  onOpen?: (key: string, checks: boolean) => void;
}) {
  const body = (
    <>
      <PrStateDrawing view={summary.view} />
      <span className="pill-text">{summary.view.label}</span>
      {summary.more > 0 && <span className="pr-state-chip-more">+{summary.more}</span>}
    </>
  );
  const data = { "data-pr-state": summary.lead.group, "data-icon": summary.view.icon, "data-tone": summary.view.tone };
  return (
    <Tooltip lines={summary.lines.map((label) => ({ label }))}>
      {(trigger) =>
        onOpen === undefined ? (
          <span className="pill pr-state-chip" data-own-hint {...data} {...trigger}>
            {body}
          </span>
        ) : (
          <button
            type="button"
            tabIndex={-1}
            className="pill pr-state-chip"
            data-own-hint
            {...data}
            {...trigger}
            onClick={(e) => {
              e.stopPropagation();
              onOpen(summary.lead.key, summary.opensOnChecks);
            }}
            onDoubleClick={(e) => e.stopPropagation()}
          >
            {body}
          </button>
        )
      }
    </Tooltip>
  );
}
