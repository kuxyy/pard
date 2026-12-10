import type { StatusTone } from "../screens/issue-list.ts";

/**
 * A status on the 16 px grid, in its `status/*` token (docs/design.md › Icons): a dashed ring
 * for backlog, a ring for todo, a ring that fills for in progress (half, until the Project says
 * how far), and a filled disc with a check or a cross for done and canceled. Decorative.
 */
export function StatusIcon({ tone }: { tone: StatusTone }) {
  return (
    <svg
      className={`status-icon ${tone}`}
      width="16"
      height="16"
      viewBox="0 0 16 16"
      fill="none"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      <Drawing tone={tone} />
    </svg>
  );
}

const RING = { cx: 8, cy: 8, r: 6.25, stroke: "currentColor", strokeWidth: 1.5 } as const;

function Drawing({ tone }: { tone: StatusTone }) {
  switch (tone) {
    case "backlog":
      return <circle {...RING} strokeDasharray="1.6 2.1" />;
    case "todo":
      return <circle {...RING} />;
    case "in-progress":
      return (
        <>
          <circle {...RING} />
          <path d="M8 8V4.5A3.5 3.5 0 0 1 8 11.5Z" fill="currentColor" />
        </>
      );
    case "done":
      return (
        <>
          <circle cx={8} cy={8} r={7} fill="currentColor" />
          <path className="cut" d="M5.2 8.2l1.9 1.9 3.7-3.8" strokeWidth={1.6} />
        </>
      );
    case "canceled":
      return (
        <>
          <circle cx={8} cy={8} r={7} fill="currentColor" />
          <path className="cut" d="M5.8 5.8l4.4 4.4M10.2 5.8l-4.4 4.4" strokeWidth={1.6} />
        </>
      );
  }
}
