// The icon a pard project or a saved view wears: one Keyline drawing by name, from the catalogue
// (`catalogue.ts`), 14 px in `currentColor` or in a hue of its own.

import { drawingOf, iconName, PROJECT_DEFAULT_ICON, VIEW_DEFAULT_ICON } from "./catalogue.ts";
import { hueColor } from "./hues.ts";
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

interface NamedProps {
  className?: string;
  /** A hue name (`hues.ts`); none, or one this build does not know, draws in the text's color. */
  color?: string | null | undefined;
}

/** A Keyline icon by name, with what to draw when the name is not in the catalogue. */
export function NamedIcon({ name, fallback, className, color }: { name: string; fallback: string } & NamedProps) {
  return <Icon drawing={useNamedDrawing(name, fallback)} className={classes(className)} color={hueColor(color)} />;
}

export function ProjectIcon({ icon, ...props }: { icon: string } & NamedProps) {
  return <NamedIcon name={icon} fallback={PROJECT_DEFAULT_ICON} {...props} />;
}

export function SavedViewIcon({ icon, ...props }: { icon: string } & NamedProps) {
  return <NamedIcon name={icon} fallback={VIEW_DEFAULT_ICON} {...props} />;
}

/** The drawing of "Not in a project". */
export function UnfiledIcon({ className }: { className?: string }) {
  return <Icon drawing={UNFILED_DRAWING} className={classes(className)} />;
}
