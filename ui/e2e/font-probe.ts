import type { Page } from "@playwright/test";

// An engine-neutral answer to "which font painted this text", for WebKit, which has no CDP: the
// Tauri window on Linux is WebKitGTK. Two questions per text element, asked in the page:
//   (a) every @font-face of its first family that covers one of its characters says "loaded"
//       once document.fonts.ready settles (a subset that failed shows "error");
//   (b) width detection: the text set in `"<family>", monospace` and in `"<family>", serif` is
//       wider or narrower than in `monospace` and in `serif` alone. If both match, the family
//       did not paint and the fallback did. Asked of the whole text and of each character, so a
//       glyph the family lacks (an arrow) is found too.

const UI = "Inter Variable";
const MONO = "Geist Mono Variable";
/**
 * Where monospace is allowed: the type utilities in base.css, code inside rendered Markdown and the
 * sign-in code (its documented exception). The browser reports the faces of an element's whole
 * line, children included, so an element that holds one of these may show monospace too.
 */
export const MONO_PLACES =
  ".code, .code-block, .sha, .branch, .diff, .markdown pre, .markdown code, .user-code";

export interface Finding {
  selector: string;
  text: string;
  family: string;
  why: string;
}

/** What the probe says of one text element, leak or not (the proof prints them all). */
export interface Row {
  selector: string;
  text: string;
  family: string;
  /** The status of each @font-face of the family that covers the text, as `loaded`, `unloaded`, `error`. */
  faces: string[];
  verdict: string;
}

/**
 * Runs in the page: one finding per element or character that a bundled face did not paint, and
 * one row per text element. It must stay self-contained: Playwright, and the WebKitGTK proof in
 * scripts/proof/webkitgtk-fonts.py, send its source into the page.
 */
export async function probe(args: { ui: string; mono: string; monoPlaces: string }): Promise<{ found: Finding[]; rows: Row[] }> {
  await document.fonts.ready;
  const found: Finding[] = [];
  const rows: Row[] = [];
  const first = (stack: string) => (stack.split(",")[0] ?? "").trim().replace(/^["']|["']$/g, "");
  const describe = (el: Element) => {
    const parts: string[] = [];
    for (let cur: Element | null = el; cur && cur !== document.body && parts.length < 4; cur = cur.parentElement) {
      const cls = [...cur.classList].slice(0, 2).map((c) => `.${c}`).join("");
      parts.unshift(`${cur.tagName.toLowerCase()}${cls}`);
    }
    return parts.join(" > ");
  };
  const inRange = (range: string, point: number) =>
    range.split(",").some((part) => {
      const [low = "", high = low] = part.trim().replace(/^U\+/i, "").split("-");
      const lo = parseInt(low.replace(/\?/g, "0"), 16);
      const hi = parseInt(high.replace(/^U\+/i, "").replace(/\?/g, "F"), 16);
      return point >= lo && point <= hi;
    });

  const bench = document.createElement("div");
  bench.style.cssText = "position:absolute;visibility:hidden;left:-9999px;top:0;white-space:pre";
  const span = document.createElement("span");
  bench.append(span);
  document.body.append(bench);
  const widths = new Map<string, number>();
  // Measured large, whatever the element's size: at 12 px a width is rounded to whole pixels in some
  // engines and configurations, and two unrelated fonts can then agree on one character.
  const width = (style: CSSStyleDeclaration, stack: string, text: string) => {
    const key = [stack, text, style.fontWeight, style.fontStyle].join("|");
    let w = widths.get(key);
    if (w === undefined) {
      span.style.cssText = "";
      span.style.fontFamily = stack;
      span.style.fontSize = "96px";
      span.style.fontWeight = style.fontWeight;
      span.style.fontStyle = style.fontStyle;
      span.textContent = text;
      w = span.getBoundingClientRect().width;
      widths.set(key, w);
    }
    return w;
  };
  /** Whether `family` painted `text`: its own metrics show against the generic fallbacks. */
  const painted = (style: CSSStyleDeclaration, family: string, text: string) => {
    // Repeat a single-character probe so sub-pixel differences do not round to the same integer
    // width as a system fallback on WebKit (e.g. "o" in Inter Variable vs DejaVu).
    const sample = [...text].length === 1 ? text.repeat(10) : text;
    return (
      width(style, `"${family}", monospace`, sample) !== width(style, "monospace", sample) ||
      width(style, `"${family}", serif`, sample) !== width(style, "serif", sample) ||
      width(style, `"${family}", sans-serif`, sample) !== width(style, "sans-serif", sample)
    );
  };

  for (const el of document.body.querySelectorAll("*")) {
    if (["SCRIPT", "STYLE", "NOSCRIPT"].includes(el.tagName) || el === bench || bench.contains(el)) continue;
    const own = [...el.childNodes]
      .filter((n) => n.nodeType === Node.TEXT_NODE)
      .map((n) => n.textContent ?? "")
      .join("")
      .trim();
    // A checkbox's value ("on") is never painted: only boxes that show their text count.
    const field =
      el instanceof HTMLTextAreaElement ||
      (el instanceof HTMLInputElement && !["checkbox", "radio", "hidden", "file", "range", "color"].includes(el.type));
    const text = own || (field ? (el.value || el.placeholder || "").trim() : "");
    if (text === "" || el.getClientRects().length === 0) continue;
    const style = getComputedStyle(el);
    if (style.visibility === "hidden") continue;
    const family = first(style.fontFamily);
    const mono = el.closest(args.monoPlaces) !== null || el.querySelector(args.monoPlaces) !== null;
    const at = describe(el);
    const before = found.length;
    const faceStates: string[] = [];
    const say = (why: string) => found.push({ selector: at, text: text.slice(0, 40), family, why });
    const row = () =>
      rows.push({
        selector: at,
        text: text.slice(0, 40),
        family,
        faces: faceStates,
        verdict: found.length === before ? "ok" : found.slice(before).map((f) => f.why).join("; "),
      });

    if (family !== args.ui && !(mono && family === args.mono)) {
      say(`the first family is "${family}", not a bundled one`);
      row();
      continue;
    }
    const chars = [...new Set([...text].filter((c) => c.trim() !== ""))];
    // (a) The subsets of the family that cover this text were fetched and decoded.
    // The italic faces of a family stay unloaded while nothing is set in italic: only the style in use counts.
    const slant = style.fontStyle === "normal" ? "normal" : "italic";
    const faces = [...document.fonts].filter(
      (f) => first(f.family) === family && (f.style === "normal" ? "normal" : "italic") === slant,
    );
    if (faces.length === 0) say(`no @font-face is registered for "${family}"`);
    for (const face of faces) {
      if (!chars.some((c) => inRange(face.unicodeRange, c.codePointAt(0) ?? 0))) continue;
      faceStates.push(face.status);
      if (face.status !== "loaded") say(`@font-face "${family}" ${face.unicodeRange.slice(0, 40)} is ${face.status}`);
    }
    // (b) The family, not its fallback, set the widths.
    if (!painted(style, family, text)) say(`"${family}, monospace" and "${family}, serif" match the fallbacks: the family did not paint`);
    const missing = chars.filter((c) => !painted(style, family, c));
    if (missing.length > 0) say(`no glyph of "${family}" for ${missing.join(" ")}: a fallback face drew it`);
    row();
  }
  bench.remove();
  return { found, rows };
}

/** The arguments of `probe`, in one place for the two callers. */
export const PROBE_ARGS = { ui: UI, mono: MONO, monoPlaces: MONO_PLACES };

/** The findings for the page as it stands. */
export async function probeFonts(page: Page): Promise<Finding[]> {
  return (await page.evaluate(probe, PROBE_ARGS)).found;
}
