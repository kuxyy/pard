// The icon a pard project or a saved view wears: one Keyline drawing by name, from the catalogue
// (`catalogue.ts`), 14 px in `currentColor`.

import { drawingOf, iconName, PROJECT_DEFAULT_ICON, VIEW_DEFAULT_ICON } from "./catalogue.ts";
import { useCatalogue } from "./icon-catalogue.ts";
import { Icon } from "./Icon.tsx";
import { KEYLINE, type Drawing } from "./keyline.ts";
import { UNFILED_DRAWING } from "./project-icons.ts";

const NOTHING: Drawing = { paths: [] };

/** `git-pull-request` → `gitPullRequest`, how `keyline.ts` names the drawings it already holds. */
function camel(name: string): string {
  return name.replace(/-([a-z0-9])/g, (_, c: string) => c.toUpperCase());
}

/**
 * The drawing of `name`, or of `fallback` when the catalogue does not have it. A drawing
 * `keyline.ts` already holds is drawn from there, so it matches the rest of the app (a few were
 * copied from an older Keyline) and shows before the catalogue lands; any other is an empty box
 * of the same size until then.
 */
export function useNamedDrawing(name: string, fallback: string): Drawing {
  const catalogue = useCatalogue();
  for (const wanted of [iconName(name), fallback]) {
    const known = (KEYLINE as Readonly<Record<string, Drawing>>)[camel(wanted)];
    if (known !== undefined) return known;
    const entry = catalogue?.[wanted];
    if (entry !== undefined) return drawingOf(entry);
    if (catalogue === null) return NOTHING;
  }
  return NOTHING;
}

function classes(className?: string) {
  return className ? `project-icon ${className}` : "project-icon";
}

/** A Keyline icon by name, with what to draw when the name is not in the catalogue. */
export function NamedIcon({ name, fallback, className }: { name: string; fallback: string; className?: string }) {
  return <Icon drawing={useNamedDrawing(name, fallback)} className={classes(className)} />;
}

export function ProjectIcon({ icon, className }: { icon: string; className?: string }) {
  return <NamedIcon name={icon} fallback={PROJECT_DEFAULT_ICON} {...(className === undefined ? {} : { className })} />;
}

export function SavedViewIcon({ icon, className }: { icon: string; className?: string }) {
  return <NamedIcon name={icon} fallback={VIEW_DEFAULT_ICON} {...(className === undefined ? {} : { className })} />;
}

/** The drawing of "Not in a project". */
export function UnfiledIcon({ className }: { className?: string }) {
  return <Icon drawing={UNFILED_DRAWING} className={classes(className)} />;
}
