// The drawing of a pard project's icon (Keyline path data: keyline.ts, mapping: project-icons.ts),
// 14 px in `currentColor`.

import type { ProjectIconView } from "../ipc/bindings.ts";
import { Icon } from "./Icon.tsx";
import { PROJECT_ICON_DRAWINGS, UNFILED_DRAWING } from "./project-icons.ts";

export function ProjectIcon({ icon, className }: { icon: ProjectIconView; className?: string }) {
  return <Icon drawing={PROJECT_ICON_DRAWINGS[icon]} className={className ? `project-icon ${className}` : "project-icon"} />;
}

/** The drawing of "Not in a project". */
export function UnfiledIcon({ className }: { className?: string }) {
  return <Icon drawing={UNFILED_DRAWING} className={className ? `project-icon ${className}` : "project-icon"} />;
}
