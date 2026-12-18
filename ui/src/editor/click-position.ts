// Clicking the rendered description opens the editor with the cursor about where the click was.
// The rendered text and the source differ by the marks, so the place is found by the word before
// the click, and failing that by how far into the text the click was.

/**
 * The offset in `source` that matches a click: `before` is the rendered text up to the click, and
 * `ratio` how far through the rendered text that is (0 to 1).
 */
export function sourceOffset(source: string, before: string, ratio: number): number {
  const guess = Math.round(Math.min(1, Math.max(0, ratio)) * source.length);
  const word = /([\p{L}\p{N}]{3,})([^\p{L}\p{N}]*)$/u.exec(before);
  if (word === null) return guess;
  const [, token = "", after = ""] = word;
  // Of the places the word is in the source, the one nearest where the ratio says it should be.
  let best = -1;
  for (let at = source.indexOf(token); at !== -1; at = source.indexOf(token, at + 1)) {
    if (best === -1 || Math.abs(at - guess) < Math.abs(best - guess)) best = at;
  }
  if (best === -1) return guess;
  return Math.min(source.length, best + token.length + (after.length > 0 ? 1 : 0));
}

/** Where in `source` the click on `root` (the rendered Markdown) was. */
export function clickedSourceOffset(root: HTMLElement, source: string, click: { clientX: number; clientY: number }): number {
  const doc = root.ownerDocument;
  let node: Node | null = null;
  let offset = 0;
  if (typeof doc.caretPositionFromPoint === "function") {
    const at = doc.caretPositionFromPoint(click.clientX, click.clientY);
    if (at !== null) [node, offset] = [at.offsetNode, at.offset];
  } else if (typeof doc.caretRangeFromPoint === "function") {
    const at = doc.caretRangeFromPoint(click.clientX, click.clientY);
    if (at !== null) [node, offset] = [at.startContainer, at.startOffset];
  }
  if (node === null || !root.contains(node)) return source.length;
  const range = doc.createRange();
  range.selectNodeContents(root);
  range.setEnd(node, offset);
  const before = range.toString();
  const total = root.textContent?.length ?? 0;
  return sourceOffset(source, before, total === 0 ? 1 : before.length / total);
}
