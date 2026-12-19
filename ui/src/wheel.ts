import { atScrollEdge } from "./wheel-math.ts";

// WebKitGTK scales deltaY with the viewport. The legacy wheel units stay
// constant across window sizes and reflect the compositor's scroll factor.
// WheelEvent has no device type, so leave fine and multi-axis input native.
function wheelUnits(event: WheelEvent): number {
  const units = (event as WheelEvent & { wheelDeltaY?: number }).wheelDeltaY ?? 0;
  return event.deltaMode === WheelEvent.DOM_DELTA_PIXEL && !event.deltaX &&
    Math.abs(units) >= 30 && units * event.deltaY < 0 ? -units : 0;
}

export function installWheel(root: HTMLElement) {
  if (!/Linux.*AppleWebKit.*Version\/.*Safari/.test(navigator.userAgent)) return;

  const duration = parseFloat(getComputedStyle(root).getPropertyValue("--duration-wheel"));
  if (!(duration > 0)) return;
  const steps: { start: number; distance: number }[] = [];
  let pane: HTMLElement | null = null;
  let origin = 0;
  let last = 0;
  let frame = 0;

  function stop() {
    cancelAnimationFrame(frame);
    steps.length = 0;
    pane = null;
  }

  function tick(now: number) {
    if (!pane?.isConnected || pane.scrollTop !== last) return stop();
    // Each step has its own smoothstep curve. Overlapping steps add velocity
    // without restarting the first step or accumulating rounding errors.
    let top = origin;
    for (const step of steps) {
      const t = Math.max(0, Math.min(1, (now - step.start) / duration));
      top += step.distance * t * t * (3 - 2 * t);
    }
    pane.scrollTop = Math.round(top);
    last = pane.scrollTop;
    while (steps[0] && now - steps[0].start >= duration) {
      origin += steps[0].distance;
      steps.shift();
    }
    if (steps.length && last === Math.round(top)) frame = requestAnimationFrame(tick);
    else stop();
  }

  root.addEventListener("wheel", (event) => {
    const units = wheelUnits(event);
    if (!event.cancelable || event.defaultPrevented || event.ctrlKey || event.metaKey ||
        event.altKey || event.shiftKey || !units ||
        matchMedia("(prefers-reduced-motion: reduce)").matches) return stop();

    for (const el of event.composedPath()) {
      if (!(el instanceof HTMLElement) || el.scrollHeight <= el.clientHeight ||
          !["auto", "scroll"].includes(getComputedStyle(el).overflowY)) continue;
      const top = el.scrollTop;
      if (atScrollEdge(event.deltaY, top, el.scrollHeight, el.clientHeight)) return stop();
      event.preventDefault();
      if (pane !== el || last !== top || !steps[0] || steps[0].distance * event.deltaY < 0) {
        stop();
        pane = el;
        origin = last = top;
        frame = requestAnimationFrame(tick);
      }
      // Match the browser's 80 CSS pixels per unscaled wheel unit.
      steps.push({ start: performance.now(), distance: units * 80 / 120 });
      return;
    }
    stop();
  }, { passive: false });
  root.addEventListener("pointerdown", stop, true);
  root.addEventListener("keydown", stop, true);
}
