import "./ColorSwatches.css";
import { useRef, type KeyboardEvent } from "react";
import { hueColor, hueLabel, HUES, type Hue } from "../icons/hues.ts";
import { pressed } from "../shortcuts/registry.ts";
import { Tooltip } from "./Tooltip.tsx";

const CHOICES: readonly (Hue | null)[] = [null, ...HUES];

/**
 * The colors an icon can be drawn in, as radios: none first, then the hues. One is in the Tab
 * order; `←` and `→` move and pick.
 */
export function ColorSwatches({ color, onColor }: { color: string | null; onColor: (color: string | null) => void }) {
  const buttons = useRef<(HTMLButtonElement | null)[]>([]);
  // A name this build does not know checks none; Tab still has to reach the group.
  const checked = CHOICES.findIndex((choice) => choice === color);

  const onKey = (e: KeyboardEvent, index: number) => {
    const step = pressed(e, "grid.right") ? 1 : pressed(e, "grid.left") ? -1 : 0;
    if (step === 0) return;
    e.preventDefault();
    e.stopPropagation();
    const next = (index + step + CHOICES.length) % CHOICES.length;
    buttons.current[next]?.focus();
    onColor(CHOICES[next] ?? null);
  };

  return (
    // A click leaves the focus where it was: WebKit does not focus a clicked button, and the
    // picker closes when its focus leaves.
    <div className="color-swatches" role="radiogroup" aria-label="Color" onMouseDown={(e) => e.preventDefault()}>
      {CHOICES.map((choice, index) => {
        const label = choice === null ? "No color" : hueLabel(choice);
        return (
          <Tooltip key={label} label={label}>
            {(trigger) => (
              <button
                ref={(button) => {
                  buttons.current[index] = button;
                }}
                type="button"
                role="radio"
                className="color-swatch"
                aria-label={label}
                aria-checked={index === checked}
                tabIndex={index === Math.max(checked, 0) ? 0 : -1}
                onClick={() => onColor(choice)}
                onKeyDown={(e) => onKey(e, index)}
                {...trigger}
              >
                <span
                  className={choice === null ? "color-swatch-dot none" : "color-swatch-dot"}
                  style={choice === null ? undefined : { backgroundColor: hueColor(choice) }}
                />
              </button>
            )}
          </Tooltip>
        );
      })}
    </div>
  );
}
