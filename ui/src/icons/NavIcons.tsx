// Navigation and action icons of the app shell, 16 px in `currentColor` (docs/design.md › Icons).
// Path data copied from the libraries, without a dependency on them:
// - Octicons (@primer/octicons 19.43.0), MIT License, Copyright (c) GitHub Inc.
//   https://github.com/primer/octicons/blob/main/LICENSE
// - Lucide (lucide-static 1.91.0), ISC License, Copyright (c) Lucide Contributors.
//   https://github.com/lucide-icons/lucide/blob/main/LICENSE

import type { ReactNode } from "react";

/** An Octicon: filled shapes on its 16 px grid. */
function Octicon({ children }: { children: ReactNode }) {
  return (
    <svg className="nav-icon" width="16" height="16" viewBox="0 0 16 16" fill="currentColor" aria-hidden="true">
      {children}
    </svg>
  );
}

/** A Lucide icon: a stroke that comes out 1.5 px at 16 px, as the app's own drawings. */
function Lucide({ children }: { children: ReactNode }) {
  return (
    <svg
      className="nav-icon"
      width="16"
      height="16"
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="2.25"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      {children}
    </svg>
  );
}

/** Octicons `inbox`. */
export function InboxIcon() {
  return (
    <Octicon>
      <path d="M2.8 2.06A1.75 1.75 0 0 1 4.41 1h7.18c.7 0 1.333.417 1.61 1.06l2.74 6.395c.04.093.06.194.06.295v4.5A1.75 1.75 0 0 1 14.25 15H1.75A1.75 1.75 0 0 1 0 13.25v-4.5c0-.101.02-.202.06-.295Zm1.61.44a.25.25 0 0 0-.23.152L1.887 8H4.75a.75.75 0 0 1 .6.3L6.625 10h2.75l1.275-1.7a.75.75 0 0 1 .6-.3h2.863L11.82 2.652a.25.25 0 0 0-.23-.152Zm10.09 7h-2.875l-1.275 1.7a.75.75 0 0 1-.6.3h-3.5a.75.75 0 0 1-.6-.3L4.375 9.5H1.5v3.75c0 .138.112.25.25.25h12.5a.25.25 0 0 0 .25-.25Z" />
    </Octicon>
  );
}

/** Octicons `issue-opened`. */
export function IssuesIcon() {
  return (
    <Octicon>
      <path d="M8 9.5a1.5 1.5 0 1 0 0-3 1.5 1.5 0 0 0 0 3Z" />
      <path d="M8 0a8 8 0 1 1 0 16A8 8 0 0 1 8 0ZM1.5 8a6.5 6.5 0 1 0 13 0 6.5 6.5 0 0 0-13 0Z" />
    </Octicon>
  );
}

/** Octicons `git-pull-request`. */
export function PullRequestsIcon() {
  return (
    <Octicon>
      <path d="M1.5 3.25a2.25 2.25 0 1 1 3 2.122v5.256a2.251 2.251 0 1 1-1.5 0V5.372A2.25 2.25 0 0 1 1.5 3.25Zm5.677-.177L9.573.677A.25.25 0 0 1 10 .854V2.5h1A2.5 2.5 0 0 1 13.5 5v5.628a2.251 2.251 0 1 1-1.5 0V5a1 1 0 0 0-1-1h-1v1.646a.25.25 0 0 1-.427.177L7.177 3.427a.25.25 0 0 1 0-.354ZM3.75 2.5a.75.75 0 1 0 0 1.5.75.75 0 0 0 0-1.5Zm0 9.5a.75.75 0 1 0 0 1.5.75.75 0 0 0 0-1.5Zm8.25.75a.75.75 0 1 0 1.5 0 .75.75 0 0 0-1.5 0Z" />
    </Octicon>
  );
}

/** Octicons `package`. */
export function ReleasesIcon() {
  return (
    <Octicon>
      <path d="m8.878.392 5.25 3.045c.54.314.872.89.872 1.514v6.098a1.75 1.75 0 0 1-.872 1.514l-5.25 3.045a1.75 1.75 0 0 1-1.756 0l-5.25-3.045A1.75 1.75 0 0 1 1 11.049V4.951c0-.624.332-1.201.872-1.514L7.122.392a1.75 1.75 0 0 1 1.756 0ZM7.875 1.69l-4.63 2.685L8 7.133l4.755-2.758-4.63-2.685a.248.248 0 0 0-.25 0ZM2.5 5.677v5.372c0 .09.047.171.125.216l4.625 2.683V8.432Zm6.25 8.271 4.625-2.683a.25.25 0 0 0 .125-.216V5.677L8.75 8.432Z" />
    </Octicon>
  );
}

/** Octicons `workflow`. */
export function ActionsIcon() {
  return (
    <Octicon>
      <path d="M0 1.75C0 .784.784 0 1.75 0h3.5C6.216 0 7 .784 7 1.75v3.5A1.75 1.75 0 0 1 5.25 7H4v4a1 1 0 0 0 1 1h4v-1.25C9 9.784 9.784 9 10.75 9h3.5c.966 0 1.75.784 1.75 1.75v3.5A1.75 1.75 0 0 1 14.25 16h-3.5A1.75 1.75 0 0 1 9 14.25v-.75H5A2.5 2.5 0 0 1 2.5 11V7h-.75A1.75 1.75 0 0 1 0 5.25Zm1.75-.25a.25.25 0 0 0-.25.25v3.5c0 .138.112.25.25.25h3.5a.25.25 0 0 0 .25-.25v-3.5a.25.25 0 0 0-.25-.25Zm9 9a.25.25 0 0 0-.25.25v3.5c0 .138.112.25.25.25h3.5a.25.25 0 0 0 .25-.25v-3.5a.25.25 0 0 0-.25-.25Z" />
    </Octicon>
  );
}

/** Octicons `repo`. */
export function SourcesIcon() {
  return (
    <Octicon>
      <path d="M2 2.5A2.5 2.5 0 0 1 4.5 0h8.75a.75.75 0 0 1 .75.75v12.5a.75.75 0 0 1-.75.75h-2.5a.75.75 0 0 1 0-1.5h1.75v-2h-8a1 1 0 0 0-.714 1.7.75.75 0 1 1-1.072 1.05A2.495 2.495 0 0 1 2 11.5Zm10.5-1h-8a1 1 0 0 0-1 1v6.708A2.486 2.486 0 0 1 4.5 9h8ZM5 12.25a.25.25 0 0 1 .25-.25h3.5a.25.25 0 0 1 .25.25v3.25a.25.25 0 0 1-.4.2l-1.45-1.087a.249.249 0 0 0-.3 0L5.4 15.7a.25.25 0 0 1-.4-.2Z" />
    </Octicon>
  );
}

/** Lucide `file-text`. */
export function DocumentsIcon() {
  return (
    <Lucide>
      <path d="M6 22a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h8a2.4 2.4 0 0 1 1.704.706l3.588 3.588A2.4 2.4 0 0 1 20 8v12a2 2 0 0 1-2 2z" />
      <path d="M14 2v5a1 1 0 0 0 1 1h5" />
      <path d="M10 9H8" />
      <path d="M16 13H8" />
      <path d="M16 17H8" />
    </Lucide>
  );
}

/** Lucide `palette`. */
export function AppearanceIcon() {
  return (
    <Lucide>
      <path d="M12 22a1 1 0 0 1 0-20 10 9 0 0 1 10 9 5 5 0 0 1-5 5h-2.25a1.75 1.75 0 0 0-1.4 2.8l.3.4a1.75 1.75 0 0 1-1.4 2.8z" />
      <circle cx="13.5" cy="6.5" r=".5" fill="currentColor" />
      <circle cx="17.5" cy="10.5" r=".5" fill="currentColor" />
      <circle cx="6.5" cy="12.5" r=".5" fill="currentColor" />
      <circle cx="8.5" cy="7.5" r=".5" fill="currentColor" />
    </Lucide>
  );
}

/** Lucide `command`. */
export function CommandsIcon() {
  return (
    <Lucide>
      <path d="M15 6v12a3 3 0 1 0 3-3H6a3 3 0 1 0 3 3V6a3 3 0 1 0-3 3h12a3 3 0 1 0-3-3" />
    </Lucide>
  );
}

/** Lucide `refresh-cw`. */
export function SyncIcon() {
  return (
    <Lucide>
      <path d="M3 12a9 9 0 0 1 9-9 9.75 9.75 0 0 1 6.74 2.74L21 8" />
      <path d="M21 3v5h-5" />
      <path d="M21 12a9 9 0 0 1-9 9 9.75 9.75 0 0 1-6.74-2.74L3 16" />
      <path d="M8 16H3v5" />
    </Lucide>
  );
}

/** Lucide `log-out`. */
export function SignOutIcon() {
  return (
    <Lucide>
      <path d="m16 17 5-5-5-5" />
      <path d="M21 12H9" />
      <path d="M9 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4" />
    </Lucide>
  );
}

/** Lucide `info`. */
export function InfoIcon() {
  return (
    <Lucide>
      <circle cx="12" cy="12" r="10" />
      <path d="M12 16v-4" />
      <path d="M12 8h.01" />
    </Lucide>
  );
}

/** Lucide `x`. */
export function CloseIcon() {
  return (
    <Lucide>
      <path d="M18 6 6 18" />
      <path d="m6 6 12 12" />
    </Lucide>
  );
}

/** The pard mark (assets/brand/mark.svg), in the color of its text. */
export function PardMark() {
  return (
    <svg className="brand-mark" height="16" viewBox="0 0 100.00 88.31" fill="currentColor" aria-hidden="true">
      <path d="M24.48 18.26C24.12 18.64 23.90 18.92 23.39 19.41C22.37 20.41 20.23 22.24 18.57 23.77C16.78 25.42 14.69 27.40 13.04 28.98C11.69 30.28 10.37 31.56 9.39 32.56C8.71 33.26 8.31 33.70 7.71 34.37C6.98 35.18 6.00 36.28 5.36 37.10C4.87 37.72 4.55 38.16 4.13 38.81C3.62 39.61 3.03 40.64 2.57 41.56C2.14 42.44 1.79 43.24 1.44 44.20C1.04 45.32 0.61 46.78 0.38 47.91C0.20 48.82 0.17 49.10 0.09 50.45C-0.21 55.53 -0.19 83.44 0.04 86.99C0.08 87.60 0.14 87.70 0.19 88.06C0.49 88.12 0.61 88.19 1.11 88.24C3.16 88.44 12.54 88.35 16.88 88.31C19.92 88.29 22.06 88.20 24.65 88.14C25.00 87.76 25.27 87.52 25.70 87.00C26.50 86.03 27.86 84.05 28.97 82.62C30.06 81.22 31.20 79.78 32.27 78.52C33.23 77.39 34.16 76.34 35.08 75.39C35.90 74.54 36.59 73.88 37.50 73.08C38.57 72.12 39.97 70.96 41.13 70.07C42.16 69.29 43.03 68.67 44.12 67.98C45.36 67.21 46.90 66.37 48.21 65.72C49.37 65.13 50.48 64.64 51.57 64.20C52.58 63.79 53.54 63.45 54.54 63.14C55.51 62.84 56.43 62.60 57.47 62.37C58.63 62.11 60.19 61.85 61.19 61.70C61.86 61.60 62.19 61.55 62.88 61.51C63.98 61.43 65.72 61.39 67.12 61.40C68.50 61.40 69.53 61.38 71.21 61.53C73.97 61.77 80.09 62.90 82.09 63.11C82.85 63.20 83.16 63.21 83.67 63.22C84.17 63.24 84.66 63.23 85.13 63.19C85.56 63.15 85.96 63.09 86.38 62.99C86.81 62.89 87.27 62.74 87.68 62.57C88.07 62.41 88.40 62.25 88.78 62.00C89.23 61.70 89.76 61.29 90.17 60.83C90.59 60.37 90.79 60.02 91.26 59.23C92.39 57.31 94.93 51.85 96.42 48.94C97.53 46.79 98.87 44.49 99.38 43.36C99.59 42.89 99.68 42.69 99.77 42.34C99.85 41.99 99.90 41.58 99.90 41.26C99.90 41.00 99.87 40.80 99.82 40.58C99.77 40.36 99.69 40.15 99.59 39.95C99.49 39.74 99.37 39.57 99.22 39.37C99.03 39.14 98.93 39.02 98.54 38.66C96.71 36.97 84.50 27.48 82.26 25.48C81.65 24.93 81.60 24.87 81.15 24.38C80.31 23.49 78.73 21.40 77.81 20.46C77.23 19.87 76.83 19.55 76.30 19.13C75.75 18.71 75.23 18.34 74.58 17.93C73.78 17.43 72.76 16.85 71.82 16.37C70.89 15.89 70.00 15.50 68.97 15.05C67.77 14.52 66.34 13.91 65.05 13.42C63.83 12.96 62.70 12.57 61.43 12.17C60.05 11.73 58.57 11.31 57.07 10.92C55.46 10.51 53.60 10.07 52.07 9.76C50.79 9.49 49.60 9.28 48.50 9.11C47.55 8.96 46.51 8.90 45.83 8.76C45.40 8.67 45.12 8.63 44.78 8.47C44.40 8.30 44.09 8.09 43.68 7.72C43.00 7.11 42.13 5.78 41.31 4.92C40.53 4.10 39.68 3.26 38.89 2.65C38.21 2.13 37.59 1.74 36.89 1.38C36.21 1.03 35.43 0.73 34.74 0.51C34.13 0.32 33.57 0.19 32.98 0.11C32.41 0.03 31.82 0.01 31.27 0.02C30.75 0.03 30.26 0.06 29.76 0.15C29.24 0.25 28.71 0.40 28.20 0.58C27.69 0.76 27.17 0.99 26.70 1.25C26.25 1.50 25.84 1.78 25.44 2.11C25.01 2.46 24.58 2.88 24.22 3.29C23.88 3.69 23.60 4.10 23.34 4.54C23.07 5.01 22.84 5.52 22.64 6.03C22.45 6.55 22.30 7.09 22.19 7.62C22.08 8.13 22.02 8.63 21.99 9.15C21.95 9.71 21.96 10.31 22.00 10.86C22.05 11.38 22.14 11.87 22.25 12.38C22.36 12.91 22.47 13.32 22.69 13.97C23.07 15.06 23.89 16.83 24.48 18.26Z" />
    </svg>
  );
}

/** Lucide `cloud`: the projects are kept in a private repository. */
export function CloudIcon() {
  return (
    <Lucide>
      <path d="M17.5 19H9a7 7 0 1 1 6.71-9h1.79a4.5 4.5 0 1 1 0 9Z" />
    </Lucide>
  );
}

/** Lucide `cloud-off`: the projects stay on this computer. */
export function CloudOffIcon() {
  return (
    <Lucide>
      <path d="m2 2 20 20" />
      <path d="M5.782 5.782A7 7 0 0 0 9 19h8.5a4.5 4.5 0 0 0 1.307-.193" />
      <path d="M21.532 16.5A4.5 4.5 0 0 0 17.5 10h-1.79A7.008 7.008 0 0 0 10 5.07" />
    </Lucide>
  );
}

/** Lucide `cloud-alert`: the sync stopped. */
export function CloudAlertIcon() {
  return (
    <Lucide>
      <path d="M12 12v4" />
      <path d="M12 20h.01" />
      <path d="M8.128 16.949A7 7 0 1 1 15.71 8h1.79a1 1 0 0 1 0 9h-1.5" />
    </Lucide>
  );
}
