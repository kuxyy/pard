import type { CheckTone } from "../screens/pr-list.ts";
import "./CheckIcon.css";

/**
 * A check's state, drawn after Lucide's `circle-check`, `circle-x`, `loader-circle`,
 * `circle-slash` and `clock` (docs/design.md › Icons), in the `check/*` color tokens.
 * Active states (`running`, `queued`) animate continuously unless reduced motion is requested.
 */
export function CheckIcon({
  tone,
  size = 14,
  className,
}: {
  tone: CheckTone;
  size?: number;
  className?: string;
}) {
  return (
    <svg
      className={className ? `check-icon ${tone} ${className}` : `check-icon ${tone}`}
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="2"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      {tone === "running" ? (
        <path d="M21 12a9 9 0 1 1-6.22-8.56" />
      ) : (
        <circle cx="12" cy="12" r="10" strokeDasharray={tone === "none" ? "3 3" : undefined} />
      )}
      {tone === "success" && <path d="m9 12 2 2 4-4" />}
      {tone === "failure" && <path d="m15 9-6 6m0-6 6 6" />}
      {tone === "skipped" && <path d="m4.9 4.9 14.2 14.2" />}
      {tone === "queued" && <path d="M12 6v6l4 2" />}
    </svg>
  );
}
