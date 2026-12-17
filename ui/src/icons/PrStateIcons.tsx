// The glyphs of the pull request state chip that the check and pull request sets lack, drawn on
// Lucide's 24 px grid (lucide-static 1.91.0, ISC License, Copyright (c) Lucide Contributors):
// `eye`, `message-square-plus`, `triangle-alert` and `ban` (docs/design.md › Icons).
// Their color is the `check/*` token of the tone, set in `screens/PrStateChip.css`.

export type PrStateGlyphKind = "eye" | "comment-plus" | "alert" | "ban";

export function PrStateGlyph({ kind, size = 14, className }: { kind: PrStateGlyphKind; size?: number; className?: string }) {
  return (
    <svg
      className={className}
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="2"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      {kind === "eye" && (
        <>
          <path d="M2.062 12.348a1 1 0 0 1 0-.696 10.75 10.75 0 0 1 19.876 0 1 1 0 0 1 0 .696 10.75 10.75 0 0 1-19.876 0" />
          <circle cx="12" cy="12" r="3" />
        </>
      )}
      {kind === "comment-plus" && (
        <>
          <path d="M21 15a2 2 0 0 1-2 2H7l-4 4V5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2z" />
          <path d="M12 7v6" />
          <path d="M9 10h6" />
        </>
      )}
      {kind === "alert" && (
        <>
          <path d="m21.73 18-8-14a2 2 0 0 0-3.48 0l-8 14A2 2 0 0 0 4 21h16a2 2 0 0 0 1.73-3" />
          <path d="M12 9v4" />
          <path d="M12 17h.01" />
        </>
      )}
      {kind === "ban" && (
        <>
          <circle cx="12" cy="12" r="10" />
          <path d="m4.9 4.9 14.2 14.2" />
        </>
      )}
    </svg>
  );
}
