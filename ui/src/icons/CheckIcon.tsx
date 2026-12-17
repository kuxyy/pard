import type { CheckTone } from "../screens/pr-list.ts";
import { Icon } from "./Icon.tsx";
import { KEYLINE, type Drawing } from "./keyline.ts";
import "./CheckIcon.css";

const TONES: Record<CheckTone, Drawing> = {
  success: KEYLINE.circleCheck,
  failure: KEYLINE.circleX,
  running: KEYLINE.loaderCircle,
  skipped: KEYLINE.circleSlash,
  queued: KEYLINE.clock,
  none: KEYLINE.circleDashed,
};

/**
 * A check's state, drawn from Keyline's `circle-check`, `circle-x`, `loader-circle`, `circle-slash`,
 * `clock` and `circle-dashed` (docs/design.md › Icons), in the `check/*` color tokens.
 * Active states (`running`, `queued`) animate continuously unless reduced motion is requested.
 */
export function CheckIcon({
  tone,
  size = 14,
  className,
}: {
  tone: CheckTone;
  size?: number;
  className?: string;
}) {
  return <Icon size={size} drawing={TONES[tone]} className={className ? `check-icon ${tone} ${className}` : `check-icon ${tone}`} />;
}
