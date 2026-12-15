// The pure part of the tooltip's timing (use-tooltip.ts): the first tooltip of a hover streak
// waits for the delay, and a neighbour hovered right after shows at once.

/** A CSS time (`500ms`, `.5s`) in milliseconds; 0 when it is not one. */
export function parseDuration(value: string): number {
  const match = /^\s*(\d*\.?\d+)(ms|s)\s*$/.exec(value);
  return match === null ? 0 : Number(match[1]) * (match[2] === "s" ? 1000 : 1);
}

export function createTooltipStreak() {
  let leftAt: number | null = null;
  return {
    /**
     * How long a tooltip hovered at `now` waits: `delay` is the first one's wait, and `window` how
     * long after the pointer leaves a shown one the next is still instant.
     */
    delay(now: number, delay: number, window: number): number {
      return leftAt !== null && now - leftAt <= window ? 0 : delay;
    },
    /** The pointer left a control whose tooltip was showing: the streak's window opens. */
    left(now: number) {
      leftAt = now;
    },
    /** The tooltip was dismissed (a click, Esc): the next one waits again. */
    end() {
      leftAt = null;
    },
  };
}

/** One streak for the whole window: neighbours are separate <Tooltip> instances. */
export const tooltipStreak = createTooltipStreak();
