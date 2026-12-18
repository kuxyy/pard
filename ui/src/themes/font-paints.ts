// Whether the window can paint a font family by name, for the font menus of Appearance. The engine
// lists installed families, but a saved name can outlive its font (uninstalled, renamed), and a
// bundled name only paints once its subset is fetched. Engine-neutral, so it holds in WebKitGTK:
// width detection. The sample set in `"<family>", monospace` and in `"<family>", serif` is compared
// with `monospace` and `serif` alone; if both match, the family did not paint (e2e/font-probe.ts
// asks the same of every text on a screen).

const SAMPLE = "mmmmmmmmmmlliWW0123 Hamburgefonstiv";

function width(span: HTMLElement, stack: string): number {
  span.style.fontFamily = stack;
  return span.getBoundingClientRect().width;
}

/** Resolves true when `family` paints text in this window. */
export async function fontPaints(family: string): Promise<boolean> {
  const quoted = `"${family.replaceAll("\\", "\\\\").replaceAll('"', '\\"')}"`;
  // A bundled family is fetched on first use: ask for it, and measure once it is decoded.
  await document.fonts.load(`16px ${quoted}`, SAMPLE).catch(() => []);
  const bench = document.createElement("div");
  bench.style.cssText = "position:absolute;visibility:hidden;left:-9999px;top:0;white-space:pre;font-size:32px";
  const span = document.createElement("span");
  span.textContent = SAMPLE;
  bench.append(span);
  document.body.append(bench);
  try {
    return (
      width(span, `${quoted}, monospace`) !== width(span, "monospace") ||
      width(span, `${quoted}, serif`) !== width(span, "serif")
    );
  } finally {
    bench.remove();
  }
}
