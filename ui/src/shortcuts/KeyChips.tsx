import "./Keys.css";
import { Icon } from "../icons/Icon.tsx";
import { KEY_GLYPHS } from "./key-glyphs.ts";

/** Key chips; `className` is the chip's class (`key`, or a screen's own `*-key`). */
export function KeyChips({ keys, className = "key" }: { keys: readonly string[]; className?: string }) {
  return (
    <>
      {keys.map((chip, i) => {
        const glyph = KEY_GLYPHS[chip];
        return (
          <kbd key={`${chip}-${i}`} className={className}>
            {glyph === undefined ? chip : <Icon drawing={glyph.drawing} size={11} />}
            {glyph === undefined ? null : <span className="sr-only">{glyph.name}</span>}
          </kbd>
        );
      })}
    </>
  );
}
