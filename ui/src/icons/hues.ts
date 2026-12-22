// The colors a pard project or a saved view draws its icon in, by name. The engine keeps the name;
// the theme's `hue/*` tokens hold the values.

export const HUES = ["red", "orange", "yellow", "green", "teal", "blue", "purple", "pink"] as const;

export type Hue = (typeof HUES)[number];

/** The CSS color of `color`, or `undefined` (the icon as it is) for none or a name this build does not know. */
export function hueColor(color: string | null | undefined): string | undefined {
  return (HUES as readonly string[]).includes(color ?? "") ? `var(--hue-${color})` : undefined;
}

export function hueLabel(hue: Hue): string {
  return hue.charAt(0).toUpperCase() + hue.slice(1);
}
