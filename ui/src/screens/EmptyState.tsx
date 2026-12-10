import type { ReactNode } from "react";

interface Props {
  title: string;
  text: string;
  /** Below the text: progress, a button. */
  children?: ReactNode;
}

/** A screen with nothing to show yet: a drawing, a title and a line of text, centered. */
export function EmptyState({ title, text, children }: Props) {
  return (
    <section className="empty-state" aria-label={title}>
      <EmptyDrawing />
      <h2 className="empty-title">{title}</h2>
      <p className="empty-text secondary">{text}</p>
      {children}
    </section>
  );
}

/**
 * Three stacked issue rows, each with a status ring and a title line; the front one is done.
 * Strokes and fills come from CSS classes, so the drawing follows the theme.
 */
function EmptyDrawing() {
  return (
    <svg className="empty-drawing" width="112" height="88" viewBox="0 0 112 88" aria-hidden="true">
      <rect className="empty-card back" x="20" y="4" width="72" height="22" rx="6" />
      <rect className="empty-card middle" x="12" y="22" width="88" height="26" rx="7" />
      <circle className="empty-ring dashed" cx="27" cy="35" r="5" />
      <rect className="empty-line" x="39" y="33" width="42" height="4" rx="2" />
      <rect className="empty-card front" x="4" y="44" width="104" height="38" rx="8" />
      <circle className="empty-ring done" cx="23" cy="63" r="7" />
      <path className="empty-check" d="M19.5 63.2l2.4 2.4 4.6-4.8" />
      <rect className="empty-line strong" x="38" y="57" width="52" height="5" rx="2.5" />
      <rect className="empty-line" x="38" y="66" width="34" height="4" rx="2" />
    </svg>
  );
}
