// The one base of every icon drawn from `keyline.ts`: Keyline's 24 px viewBox, stroked
// `currentColor` at its width 2 with round caps and joins. The drawing's ink is about 12.8 px in a
// 14 px box, the size of the 11 to 13 px text it sits beside (docs/design.md › Icons).

import type { ReactNode } from "react";
import type { Drawing } from "./keyline.ts";

export interface IconProps {
  size?: number;
  className?: string;
}

/** The stroke width of every Keyline drawing, on its 24 px viewBox. */
export const ICON_STROKE = 2;

interface BaseProps extends IconProps {
  drawing: Drawing;
  /** The CSS color it is drawn in, in place of the text's. */
  color?: string | undefined;
  /** More shapes, for the few drawings that are not only paths. */
  children?: ReactNode;
}

export function Icon({ drawing, color, size = 14, className, children }: BaseProps) {
  return (
    <svg
      {...(className === undefined ? {} : { className })}
      {...(color === undefined ? {} : { style: { color } })}
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth={ICON_STROKE}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      {drawing.paths.map((d) => (
        <path key={d} d={d} />
      ))}
      {drawing.fills?.map((d) => (
        <path key={d} d={d} fill="currentColor" stroke="none" />
      ))}
      {drawing.evenOdd?.map((d) => (
        <path key={d} d={d} fill="currentColor" stroke="none" fillRule="evenodd" clipRule="evenodd" />
      ))}
      {drawing.thin?.map((d) => (
        <path key={d} d={d} strokeWidth={1.5} />
      ))}
      {children}
    </svg>
  );
}

/** `a b` without the stray space when `b` is missing. */
export function cx(base: string, extra?: string): string {
  return extra ? `${base} ${extra}` : base;
}
