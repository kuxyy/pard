// The drawing of a pard project's icon (path data and attribution: project-icons.ts), 16 px in
// `currentColor`.

import type { ProjectIconView } from "../ipc/bindings.ts";
import { PROJECT_ICON_PATHS } from "./project-icons.ts";

export function ProjectIcon({ icon, className }: { icon: ProjectIconView; className?: string }) {
  return (
    <svg
      className={className ? `project-icon ${className}` : "project-icon"}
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
      {PROJECT_ICON_PATHS[icon].map((d) => (
        <path key={d} d={d} />
      ))}
    </svg>
  );
}
