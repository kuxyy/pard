import type { PriorityIconsView } from "../ipc/bindings.ts";
import type { PriorityLevel } from "../screens/issue-list.ts";

interface Props {
  level: PriorityLevel;
  /** Lines (the default) or bars: a user preference. */
  style: PriorityIconsView;
}

/**
 * A priority on the 16 px grid, in its `priority/*` token (docs/design.md › Icons). Two styles
 * the user switches between: lines that add up, with three exclamation marks for urgent, and
 * signal bars that turn into exclamation marks for urgent. Decorative: the caller labels it.
 */
export function PriorityIcon({ level, style }: Props) {
  return (
    <svg
      className={`priority-icon ${level}`}
      width="16"
      height="16"
      viewBox="0 0 16 16"
      fill="none"
      aria-hidden="true"
      data-style={style}
    >
      {style === "Lines" ? <Lines level={level} /> : <Bars level={level} />}
    </svg>
  );
}

const LINE = { stroke: "currentColor", strokeWidth: 1.5, strokeLinecap: "round" } as const;

function Lines({ level }: { level: PriorityLevel }) {
  switch (level) {
    case "none":
      return <path d="M2.5 8H13.5" {...LINE} strokeDasharray="1.5 2.5" />;
    case "low":
      return <path d="M2.5 8H13.5" {...LINE} />;
    case "medium":
      return <path d="M2.5 6H13.5M2.5 10H13.5" {...LINE} />;
    case "high":
      return <path d="M2.5 4H13.5M2.5 8H13.5M2.5 12H13.5" {...LINE} />;
    case "urgent":
      return (
        <>
          {[3.5, 8, 12.5].map((x) => (
            <g key={x}>
              <path d={`M${x} 2.5V9`} {...LINE} strokeWidth={2} />
              <circle cx={x} cy={12.75} r={1.15} fill="currentColor" />
            </g>
          ))}
        </>
      );
  }
}

/** The three bars, shortest first: x, top and height. */
const BARS = [
  [2, 9, 5],
  [6.5, 6, 8],
  [11, 3, 11],
] as const;
const LIT: Record<Exclude<PriorityLevel, "none" | "urgent">, number> = { low: 1, medium: 2, high: 3 };

function Bars({ level }: { level: PriorityLevel }) {
  if (level === "none") {
    return (
      <>
        {BARS.map(([x]) => (
          <rect key={x} x={x} y={7.25} width={3} height={1.5} rx={0.75} fill="currentColor" />
        ))}
      </>
    );
  }
  if (level === "urgent") {
    return (
      <>
        {BARS.map(([x]) => (
          <g key={x} fill="currentColor">
            <rect x={x} y={2} width={3} height={8} rx={1} />
            <rect x={x} y={11.5} width={3} height={2.5} rx={1} />
          </g>
        ))}
      </>
    );
  }
  return (
    <>
      {BARS.map(([x, y, h], at) => (
        <rect
          key={x}
          className={at < LIT[level] ? undefined : "unlit"}
          x={x}
          y={y}
          width={3}
          height={h}
          rx={1}
          fill="currentColor"
        />
      ))}
    </>
  );
}
