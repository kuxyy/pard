// The glyphs of the pull request state chip that the check and pull request sets lack, Keyline's
// `eye`, `message-square-plus`, `triangle-alert` and `ban` (keyline.ts, docs/design.md › Icons).
// Their color is the `check/*` token of the tone, set in `screens/PrStateChip.css`.

import { Icon } from "./Icon.tsx";
import { KEYLINE, type Drawing } from "./keyline.ts";

export type PrStateGlyphKind = "eye" | "comment-plus" | "alert" | "ban";

const GLYPHS: Record<PrStateGlyphKind, Drawing> = {
  eye: KEYLINE.eye,
  "comment-plus": KEYLINE.messageSquarePlus,
  alert: KEYLINE.triangleAlert,
  ban: KEYLINE.ban,
};

export function PrStateGlyph({ kind, size = 14, className }: { kind: PrStateGlyphKind; size?: number; className?: string }) {
  return <Icon size={size} drawing={GLYPHS[kind]} {...(className === undefined ? {} : { className })} />;
}
