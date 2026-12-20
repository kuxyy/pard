// Navigation and action icons of the app shell, 14 px in `currentColor` (docs/design.md › Icons).
// Every one is a Keyline drawing (keyline.ts) on the shared base (Icon.tsx), but the pard mark.

import { Icon } from "./Icon.tsx";
import { KEYLINE, type Drawing } from "./keyline.ts";

const NAV = "nav-icon";

/** Keyline `inbox`. */
export function InboxIcon() {
  return <Icon className={NAV} drawing={KEYLINE.inbox} />;
}

/**
 * The Issues page's drawing: change this one constant to change the icon. Keyline
 * `circle-progress-half`, unscaled, plus a filled center dot (`r` 2) that is our addition
 * (2026-12-17, owner). The open and closed issue state icons stay `circle-dot` and `circle-check`.
 */
const ISSUES_DRAWING: Drawing = {
  paths: KEYLINE.circleProgressHalf.paths,
  fills: ["M10 12A2 2 0 1 0 14 12A2 2 0 1 0 10 12Z"],
};

/** The Issues page. */
export function IssuesIcon() {
  return <Icon className={NAV} drawing={ISSUES_DRAWING} />;
}

/** Keyline `git-pull-request`. */
export function PullRequestsIcon() {
  return <Icon className={NAV} drawing={KEYLINE.gitPullRequest} />;
}

/** Keyline `package`: what ships. */
export function ReleasesIcon() {
  return <Icon className={NAV} drawing={KEYLINE.package} />;
}

/** Keyline `workflow`. */
export function ActionsIcon() {
  return <Icon className={NAV} drawing={KEYLINE.workflow} />;
}

/** Keyline `database-cog`: where the issues come from. */
export function SourcesIcon() {
  return <Icon className={NAV} drawing={KEYLINE.databaseCog} />;
}

/** Keyline `file-text`. */
export function DocumentsIcon() {
  return <Icon className={NAV} drawing={KEYLINE.fileText} />;
}

/** Keyline `palette`. */
export function AppearanceIcon() {
  return <Icon className={NAV} drawing={KEYLINE.palette} />;
}

/** Keyline `command`. */
export function CommandsIcon() {
  return <Icon className={NAV} drawing={KEYLINE.command} />;
}

/** Keyline `refresh-cw`. */
export function SyncIcon() {
  return <Icon className={NAV} drawing={KEYLINE.refreshCw} />;
}

/** Keyline `log-out`. */
export function SignOutIcon() {
  return <Icon className={NAV} drawing={KEYLINE.logOut} />;
}

/** Keyline `info`. */
export function InfoIcon() {
  return <Icon className={NAV} drawing={KEYLINE.info} />;
}

/** Keyline `x`. */
export function CloseIcon() {
  return <Icon className={NAV} drawing={KEYLINE.x} />;
}

/** The pard mark (assets/brand/mark.svg), in the color of its text. */
export function PardMark() {
  return (
    <svg className="brand-mark" height="16" viewBox="0 0 100.00 88.31" fill="currentColor" aria-hidden="true">
      <path d="M24.48 18.26C24.12 18.64 23.90 18.92 23.39 19.41C22.37 20.41 20.23 22.24 18.57 23.77C16.78 25.42 14.69 27.40 13.04 28.98C11.69 30.28 10.37 31.56 9.39 32.56C8.71 33.26 8.31 33.70 7.71 34.37C6.98 35.18 6.00 36.28 5.36 37.10C4.87 37.72 4.55 38.16 4.13 38.81C3.62 39.61 3.03 40.64 2.57 41.56C2.14 42.44 1.79 43.24 1.44 44.20C1.04 45.32 0.61 46.78 0.38 47.91C0.20 48.82 0.17 49.10 0.09 50.45C-0.21 55.53 -0.19 83.44 0.04 86.99C0.08 87.60 0.14 87.70 0.19 88.06C0.49 88.12 0.61 88.19 1.11 88.24C3.16 88.44 12.54 88.35 16.88 88.31C19.92 88.29 22.06 88.20 24.65 88.14C25.00 87.76 25.27 87.52 25.70 87.00C26.50 86.03 27.86 84.05 28.97 82.62C30.06 81.22 31.20 79.78 32.27 78.52C33.23 77.39 34.16 76.34 35.08 75.39C35.90 74.54 36.59 73.88 37.50 73.08C38.57 72.12 39.97 70.96 41.13 70.07C42.16 69.29 43.03 68.67 44.12 67.98C45.36 67.21 46.90 66.37 48.21 65.72C49.37 65.13 50.48 64.64 51.57 64.20C52.58 63.79 53.54 63.45 54.54 63.14C55.51 62.84 56.43 62.60 57.47 62.37C58.63 62.11 60.19 61.85 61.19 61.70C61.86 61.60 62.19 61.55 62.88 61.51C63.98 61.43 65.72 61.39 67.12 61.40C68.50 61.40 69.53 61.38 71.21 61.53C73.97 61.77 80.09 62.90 82.09 63.11C82.85 63.20 83.16 63.21 83.67 63.22C84.17 63.24 84.66 63.23 85.13 63.19C85.56 63.15 85.96 63.09 86.38 62.99C86.81 62.89 87.27 62.74 87.68 62.57C88.07 62.41 88.40 62.25 88.78 62.00C89.23 61.70 89.76 61.29 90.17 60.83C90.59 60.37 90.79 60.02 91.26 59.23C92.39 57.31 94.93 51.85 96.42 48.94C97.53 46.79 98.87 44.49 99.38 43.36C99.59 42.89 99.68 42.69 99.77 42.34C99.85 41.99 99.90 41.58 99.90 41.26C99.90 41.00 99.87 40.80 99.82 40.58C99.77 40.36 99.69 40.15 99.59 39.95C99.49 39.74 99.37 39.57 99.22 39.37C99.03 39.14 98.93 39.02 98.54 38.66C96.71 36.97 84.50 27.48 82.26 25.48C81.65 24.93 81.60 24.87 81.15 24.38C80.31 23.49 78.73 21.40 77.81 20.46C77.23 19.87 76.83 19.55 76.30 19.13C75.75 18.71 75.23 18.34 74.58 17.93C73.78 17.43 72.76 16.85 71.82 16.37C70.89 15.89 70.00 15.50 68.97 15.05C67.77 14.52 66.34 13.91 65.05 13.42C63.83 12.96 62.70 12.57 61.43 12.17C60.05 11.73 58.57 11.31 57.07 10.92C55.46 10.51 53.60 10.07 52.07 9.76C50.79 9.49 49.60 9.28 48.50 9.11C47.55 8.96 46.51 8.90 45.83 8.76C45.40 8.67 45.12 8.63 44.78 8.47C44.40 8.30 44.09 8.09 43.68 7.72C43.00 7.11 42.13 5.78 41.31 4.92C40.53 4.10 39.68 3.26 38.89 2.65C38.21 2.13 37.59 1.74 36.89 1.38C36.21 1.03 35.43 0.73 34.74 0.51C34.13 0.32 33.57 0.19 32.98 0.11C32.41 0.03 31.82 0.01 31.27 0.02C30.75 0.03 30.26 0.06 29.76 0.15C29.24 0.25 28.71 0.40 28.20 0.58C27.69 0.76 27.17 0.99 26.70 1.25C26.25 1.50 25.84 1.78 25.44 2.11C25.01 2.46 24.58 2.88 24.22 3.29C23.88 3.69 23.60 4.10 23.34 4.54C23.07 5.01 22.84 5.52 22.64 6.03C22.45 6.55 22.30 7.09 22.19 7.62C22.08 8.13 22.02 8.63 21.99 9.15C21.95 9.71 21.96 10.31 22.00 10.86C22.05 11.38 22.14 11.87 22.25 12.38C22.36 12.91 22.47 13.32 22.69 13.97C23.07 15.06 23.89 16.83 24.48 18.26Z" />
    </svg>
  );
}

/** Keyline `cloud`: the projects are kept in a private repository. */
export function CloudIcon() {
  return <Icon className={NAV} drawing={KEYLINE.cloud} />;
}

/** Keyline `cloud-off`: the projects stay on this computer. */
export function CloudOffIcon() {
  return <Icon className={NAV} drawing={KEYLINE.cloudOff} />;
}

/** Keyline `cloud-alert`: the sync stopped. */
export function CloudAlertIcon() {
  return <Icon className={NAV} drawing={KEYLINE.cloudAlert} />;
}

/** Keyline `layers`: saved views. */
export function ViewsIcon() {
  return <Icon className={NAV} drawing={KEYLINE.layers} />;
}

/** Keyline `list-filter`: the issue list's filter menu. */
export function FilterIcon() {
  return <Icon className={NAV} drawing={KEYLINE.listFilter} />;
}

/** Keyline `pin`: pin/favorite a view to the sidebar. */
export function PinIcon({ className }: { className?: string }) {
  return <Icon className={className ? `${NAV} ${className}` : NAV} drawing={KEYLINE.pin} />;
}

/** Keyline `sliders-horizontal`: customize workspace modules. */
export function CustomizeIcon() {
  return <Icon className={NAV} drawing={KEYLINE.slidersHorizontal} />;
}

/** Keyline `more-horizontal`: collapsible More drawer. */
export function MoreIcon() {
  return <Icon className={NAV} drawing={KEYLINE.moreHorizontal} />;
}

/** Small disclosure chevron for sidebar sections and expandable projects. */
export function SidebarChevron({ expanded }: { expanded: boolean }) {
  return <Icon className="sidebar-chevron" drawing={expanded ? KEYLINE.chevronDown : KEYLINE.chevronRight} />;
}
