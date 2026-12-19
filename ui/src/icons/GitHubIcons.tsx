// Shared GitHub & UI icons in `currentColor` (docs/design.md › Icons). Every one is a Keyline
// drawing (keyline.ts) on the shared base (Icon.tsx), but the GitHub mark: the one logo kept as it
// is (Octicons 19.43.0, MIT License, Copyright (c) GitHub Inc.).

import type { ReactNode } from "react";
import { cx, Icon, type IconProps } from "./Icon.tsx";
import { KEYLINE } from "./keyline.ts";

const GH = "gh-icon";

/** The GitHub mark: Octicons `mark-github`, filled, on its 16 px grid. */
function Octicon({ size = 14, className, children }: IconProps & { children: ReactNode }) {
  return (
    <svg
      className={className ? `gh-icon ${className}` : "gh-icon"}
      width={size}
      height={size}
      viewBox="0 0 16 16"
      fill="currentColor"
      aria-hidden="true"
    >
      {children}
    </svg>
  );
}

export function GitHubMarkIcon({ size = 16, className }: IconProps) {
  return (
    <Octicon size={size} className={className}>
      <path d="M6.766 11.328c-2.063-.25-3.516-1.734-3.516-3.656 0-.781.281-1.625.75-2.188-.203-.515-.172-1.609.063-2.062.625-.078 1.468.25 1.968.703.594-.187 1.219-.281 1.985-.281.765 0 1.39.094 1.953.265.484-.437 1.344-.765 1.969-.687.218.422.25 1.515.046 2.047.5.593.766 1.39.766 2.203 0 1.922-1.453 3.375-3.547 3.64.531.344.89 1.094.89 1.954v1.625c0 .468.391.734.86.547C13.781 14.359 16 11.53 16 8.03 16 3.61 12.406 0 7.984 0 3.563 0 0 3.61 0 8.031a7.88 7.88 0 0 0 5.172 7.422c.422.156.828-.125.828-.547v-1.25c-.219.094-.5.156-.75.156-1.031 0-1.64-.562-2.078-1.609-.172-.422-.36-.672-.719-.719-.187-.015-.25-.093-.25-.187 0-.188.313-.328.625-.328.453 0 .844.281 1.25.86.313.452.64.655 1.031.655s.641-.14 1-.5c.266-.265.47-.5.657-.656" />
    </Octicon>
  );
}

export type PrIconState = "open" | "draft" | "merged" | "closed";

const PR_DRAWINGS = {
  open: KEYLINE.gitPullRequest,
  draft: KEYLINE.gitPullRequestDraft,
  merged: KEYLINE.gitMerge,
  closed: KEYLINE.gitPullRequestClosed,
} as const;

/** Keyline `git-pull-request`, `git-pull-request-draft`, `git-merge` and `git-pull-request-closed`. */
export function PrStateIcon({ state, size = 14, className }: IconProps & { state: PrIconState }) {
  return <Icon size={size} className={cx(GH, cx(`pr-state-icon pr-state-${state}`, className))} drawing={PR_DRAWINGS[state]} />;
}

/** Keyline `circle-dot` and `circle-check`. */
export function IssueStateIcon({ state, size = 14, className }: IconProps & { state: "open" | "closed" }) {
  return <Icon size={size} className={cx(GH, className)} drawing={state === "closed" ? KEYLINE.circleCheck : KEYLINE.circleDot} />;
}

/** Keyline `git-branch`. */
export function BranchIcon({ size = 14, className }: IconProps) {
  return <Icon size={size} className={cx(GH, className)} drawing={KEYLINE.gitBranch} />;
}

/** Keyline `box` (for Project origin pills). */
export function ProjectCubeIcon({ size = 14, className }: IconProps) {
  return <Icon size={size} className={cx(GH, className)} drawing={KEYLINE.box} />;
}

/** Keyline `chevron-right` / `chevron-down` (disclosure arrows for groups & job steps). */
export function ChevronIcon({
  direction = "right",
  size = 14,
  className,
}: IconProps & { direction?: "right" | "down" }) {
  return <Icon size={size} className={cx(GH, className)} drawing={direction === "down" ? KEYLINE.chevronDown : KEYLINE.chevronRight} />;
}

/** Keyline `plus`. */
export function PlusIcon({ size = 14, className }: IconProps) {
  return <Icon size={size} className={cx(GH, className)} drawing={KEYLINE.plus} />;
}

/** Keyline `calendar`. */
export function CalendarIcon({ size = 14, className }: IconProps) {
  return <Icon size={size} className={cx(GH, className)} drawing={KEYLINE.calendar} />;
}

/** Keyline `clock`. */
export function ClockIcon({ size = 14, className }: IconProps) {
  return <Icon size={size} className={cx(GH, className)} drawing={KEYLINE.clock} />;
}

/** Keyline `more-horizontal`. */
export function EllipsisIcon({ size = 14, className }: IconProps) {
  return <Icon size={size} className={cx(GH, className)} drawing={KEYLINE.moreHorizontal} />;
}

/** Keyline `check` (for Done action and completed step marks). */
export function CheckMarkIcon({ size = 14, className }: IconProps) {
  return <Icon size={size} className={cx(GH, className)} drawing={KEYLINE.check} />;
}

/** Keyline `x` (for failed CI rows & close controls). */
export function CrossMarkIcon({ size = 14, className }: IconProps) {
  return <Icon size={size} className={cx(GH, className)} drawing={KEYLINE.x} />;
}

/** Keyline `package` (for Releases in Inbox). */
export function ReleaseTagIcon({ size = 14, className }: IconProps) {
  return <Icon size={size} className={cx(GH, className)} drawing={KEYLINE.package} />;
}

/** Keyline `list` (the list view). */
export function ListViewIcon({ size = 14, className }: IconProps) {
  return <Icon size={size} className={cx(GH, className)} drawing={KEYLINE.list} />;
}

/** Keyline `columns-3` (the board view). */
export function BoardViewIcon({ size = 14, className }: IconProps) {
  return <Icon size={size} className={cx(GH, className)} drawing={KEYLINE.columns3} />;
}

/** Three bars on offset days (the timeline view). */
export function TimelineViewIcon({ size = 14, className }: IconProps) {
  return <Icon size={size} className={cx(GH, className)} drawing={KEYLINE.timeline} />;
}

/** A panel with its divider on the left (the split view: list beside detail). */
export function SplitViewIcon({ size = 14, className }: IconProps) {
  return <Icon size={size} className={cx(GH, className)} drawing={KEYLINE.panelLeft} />;
}

/** Keyline `arrow-right` (from one thing to the next). */
export function ForwardArrowIcon({ size = 14, className }: IconProps) {
  return <Icon size={size} className={cx(GH, className)} drawing={KEYLINE.arrowRight} />;
}

/** Keyline `arrow-left` (back). */
export function BackArrowIcon({ size = 14, className }: IconProps) {
  return <Icon size={size} className={cx(GH, className)} drawing={KEYLINE.arrowLeft} />;
}
