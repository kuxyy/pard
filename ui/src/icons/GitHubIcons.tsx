// Shared GitHub & UI icons on a 16 px grid in `currentColor` (docs/design.md › Icons).
// Path data copied from the libraries, without a runtime dependency on them:
// - Octicons (@primer/octicons 19.43.0), MIT License, Copyright (c) GitHub Inc.
// - Lucide (lucide-static 1.91.0), ISC License, Copyright (c) Lucide Contributors.

import type { ReactNode } from "react";

interface IconProps {
  size?: number;
  className?: string;
}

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

function Lucide({ size = 14, className, children }: IconProps & { children: ReactNode }) {
  return (
    <svg
      className={className ? `gh-icon ${className}` : "gh-icon"}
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
      {children}
    </svg>
  );
}

export type PrIconState = "open" | "draft" | "merged" | "closed";

/** Octicons `git-pull-request`, `git-pull-request-draft`, `git-merge`, `git-pull-request-closed`. */
export function PrStateIcon({ state, size = 14, className }: IconProps & { state: PrIconState }) {
  const cls = className ? `pr-state-icon pr-state-${state} ${className}` : `pr-state-icon pr-state-${state}`;
  if (state === "merged") {
    return (
      <Octicon size={size} className={cls}>
        <path d="M5.45 5.154A4.25 4.25 0 0 0 9.25 7.5h1.378a2.251 2.251 0 1 1 0 1.5H9.25A5.734 5.734 0 0 1 5 7.123v3.505a2.25 2.25 0 1 1-1.5 0V5.372a2.25 2.25 0 1 1 1.95-.218ZM4.25 13.5a.75.75 0 1 0 0-1.5.75.75 0 0 0 0 1.5Zm8.5-4.5a.75.75 0 1 0 0-1.5.75.75 0 0 0 0 1.5ZM5 3.25a.75.75 0 1 0 0 .005V3.25Z" />
      </Octicon>
    );
  }
  if (state === "draft") {
    return (
      <Octicon size={size} className={cls}>
        <path d="M3.25 1A2.25 2.25 0 0 1 4 5.372v5.256a2.251 2.251 0 1 1-1.5 0V5.372A2.251 2.251 0 0 1 3.25 1Zm9.5 14a2.25 2.25 0 1 1 0-4.5 2.25 2.25 0 0 1 0 4.5ZM2.5 3.25a.75.75 0 1 0 1.5 0 .75.75 0 0 0-1.5 0ZM3.25 12a.75.75 0 1 0 0 1.5.75.75 0 0 0 0-1.5Zm9.5 0a.75.75 0 1 0 0 1.5.75.75 0 0 0 0-1.5ZM14 7.5a1.25 1.25 0 1 1-2.5 0 1.25 1.25 0 0 1 2.5 0Zm0-4.25a1.25 1.25 0 1 1-2.5 0 1.25 1.25 0 0 1 2.5 0Z" />
      </Octicon>
    );
  }
  if (state === "closed") {
    return (
      <Octicon size={size} className={cls}>
        <path d="M3.25 1A2.25 2.25 0 0 1 4 5.372v5.256a2.251 2.251 0 1 1-1.5 0V5.372A2.251 2.251 0 0 1 3.25 1Zm9.5 5.5a.75.75 0 0 1 .75.75v3.378a2.251 2.251 0 1 1-1.5 0V7.25a.75.75 0 0 1 .75-.75Zm-2.03-5.273a.75.75 0 0 1 1.06 0l.97.97.97-.97a.748.748 0 0 1 1.265.332.75.75 0 0 1-.205.729l-.97.97.97.97a.751.751 0 0 1-.018 1.042.751.751 0 0 1-1.042.018l-.97-.97-.97.97a.749.749 0 0 1-1.275-.326.749.749 0 0 1 .215-.734l.97-.97-.97-.97a.75.75 0 0 1 0-1.06ZM2.5 3.25a.75.75 0 1 0 1.5 0 .75.75 0 0 0-1.5 0ZM3.25 12a.75.75 0 1 0 0 1.5.75.75 0 0 0 0-1.5Zm9.5 0a.75.75 0 1 0 0 1.5.75.75 0 0 0 0-1.5Z" />
      </Octicon>
    );
  }
  return (
    <Octicon size={size} className={cls}>
      <path d="M1.5 3.25a2.25 2.25 0 1 1 3 2.122v5.256a2.251 2.251 0 1 1-1.5 0V5.372A2.25 2.25 0 0 1 1.5 3.25Zm5.677-.177L9.573.677A.25.25 0 0 1 10 .854V2.5h1A2.5 2.5 0 0 1 13.5 5v5.628a2.251 2.251 0 1 1-1.5 0V5a1 1 0 0 0-1-1h-1v1.646a.25.25 0 0 1-.427.177L7.177 3.427a.25.25 0 0 1 0-.354ZM3.75 2.5a.75.75 0 1 0 0 1.5.75.75 0 0 0 0-1.5Zm0 9.5a.75.75 0 1 0 0 1.5.75.75 0 0 0 0-1.5Zm8.25.75a.75.75 0 1 0 1.5 0 .75.75 0 0 0-1.5 0Z" />
    </Octicon>
  );
}

/** Octicons `issue-opened` / `issue-closed`. */
export function IssueStateIcon({ state, size = 14, className }: IconProps & { state: "open" | "closed" }) {
  if (state === "closed") {
    return (
      <Octicon size={size} className={className}>
        <path d="M11.28 6.78a.75.75 0 0 0-1.06-1.06L7.25 8.69 5.78 7.22a.75.75 0 0 0-1.06 1.06l2 2a.75.75 0 0 0 1.06 0l3.5-3.5Z" />
        <path d="M16 8A8 8 0 1 1 0 8a8 8 0 0 1 16 0Zm-1.5 0a6.5 6.5 0 1 0-13 0 6.5 6.5 0 0 0 13 0Z" />
      </Octicon>
    );
  }
  return (
    <Octicon size={size} className={className}>
      <path d="M8 9.5a1.5 1.5 0 1 0 0-3 1.5 1.5 0 0 0 0 3Z" />
      <path d="M8 0a8 8 0 1 1 0 16A8 8 0 0 1 8 0ZM1.5 8a6.5 6.5 0 1 0 13 0 6.5 6.5 0 0 0-13 0Z" />
    </Octicon>
  );
}

/** Octicons `git-branch`. */
export function BranchIcon({ size = 14, className }: IconProps) {
  return (
    <Octicon size={size} className={className}>
      <path d="M9.5 3.25a2.25 2.25 0 1 1 3 2.122V6A2.5 2.5 0 0 1 10 8.5H6a1 1 0 0 0-1 1v1.128a2.251 2.251 0 1 1-1.5 0V5.372a2.25 2.25 0 1 1 1.5 0v1.836A2.493 2.493 0 0 1 6 7h4a1 1 0 0 0 1-1v-.628A2.25 2.25 0 0 1 9.5 3.25Zm-6 0a.75.75 0 1 0 1.5 0 .75.75 0 0 0-1.5 0Zm8.25-.75a.75.75 0 1 0 0 1.5.75.75 0 0 0 0-1.5ZM4.25 12a.75.75 0 1 0 0 1.5.75.75 0 0 0 0-1.5Z" />
    </Octicon>
  );
}

/** Lucide `box` (for Project origin pills). */
export function ProjectCubeIcon({ size = 13, className }: IconProps) {
  return (
    <Lucide size={size} className={className}>
      <path d="M21 8a2 2 0 0 0-1-1.73l-7-4a2 2 0 0 0-2 0l-7 4A2 2 0 0 0 3 8v8a2 2 0 0 0 1 1.73l7 4a2 2 0 0 0 2 0l7-4A2 2 0 0 0 21 16Z" />
      <path d="m3.3 7 8.7 5 8.7-5" />
      <path d="M12 22V12" />
    </Lucide>
  );
}

/** Lucide `chevron-right` / `chevron-down` (disclosure arrows for groups & job steps). */
export function ChevronIcon({
  direction = "right",
  size = 14,
  className,
}: IconProps & { direction?: "right" | "down" }) {
  return (
    <Lucide size={size} className={className}>
      {direction === "down" ? <path d="m6 9 6 6 6-6" /> : <path d="m9 18 6-6-6-6" />}
    </Lucide>
  );
}

/** Lucide `plus`. */
export function PlusIcon({ size = 14, className }: IconProps) {
  return (
    <Lucide size={size} className={className}>
      <path d="M5 12h14" />
      <path d="M12 5v14" />
    </Lucide>
  );
}

/** Lucide `calendar`. */
export function CalendarIcon({ size = 14, className }: IconProps) {
  return (
    <Lucide size={size} className={className}>
      <path d="M8 2v4" />
      <path d="M16 2v4" />
      <rect width="18" height="18" x="3" y="4" rx="2" />
      <path d="M3 10h18" />
    </Lucide>
  );
}

/** Lucide `clock`. */
export function ClockIcon({ size = 14, className }: IconProps) {
  return (
    <Lucide size={size} className={className}>
      <circle cx="12" cy="12" r="10" />
      <polyline points="12 6 12 12 16 14" />
    </Lucide>
  );
}

/** Lucide `ellipsis`. */
export function EllipsisIcon({ size = 14, className }: IconProps) {
  return (
    <Lucide size={size} className={className}>
      <circle cx="12" cy="12" r="1" />
      <circle cx="19" cy="12" r="1" />
      <circle cx="5" cy="12" r="1" />
    </Lucide>
  );
}

/** Lucide `check` (for Done action and completed step marks). */
export function CheckMarkIcon({ size = 14, className }: IconProps) {
  return (
    <Lucide size={size} className={className}>
      <path d="M20 6 9 17l-5-5" />
    </Lucide>
  );
}

/** Lucide `x` (for failed CI rows & close controls). */
export function CrossMarkIcon({ size = 14, className }: IconProps) {
  return (
    <Lucide size={size} className={className}>
      <path d="M18 6 6 18" />
      <path d="m6 6 12 12" />
    </Lucide>
  );
}

/** Octicons `package` (for Releases in Inbox). */
export function ReleaseTagIcon({ size = 14, className }: IconProps) {
  return (
    <Octicon size={size} className={className}>
      <path d="m8.878.392 5.25 3.045c.54.314.872.89.872 1.514v6.098a1.75 1.75 0 0 1-.872 1.514l-5.25 3.045a1.75 1.75 0 0 1-1.756 0l-5.25-3.045A1.75 1.75 0 0 1 1 11.049V4.951c0-.624.332-1.201.872-1.514L7.122.392a1.75 1.75 0 0 1 1.756 0ZM7.875 1.69l-4.63 2.685L8 7.133l4.755-2.758-4.63-2.685a.248.248 0 0 0-.25 0ZM2.5 5.677v5.372c0 .09.047.171.125.216l4.625 2.683V8.432Zm6.25 8.271 4.625-2.683a.25.25 0 0 0 .125-.216V5.677L8.75 8.432Z" />
    </Octicon>
  );
}
