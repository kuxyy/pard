// ADR-0007's gate: the editor hands back the bytes it was given. The source text is the
// document, so nothing is ever re-serialized; this proves it over every document of the
// repository and over bodies shaped like GitHub's.

import { test } from "node:test";
import assert from "node:assert/strict";
// eslint-disable-next-line pard/no-ui-network -- a test that reads the repository's own documents; nothing here ships
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";

import { FIXTURES, pickWord } from "./corpus.ts";
import { openMarkdown, readMarkdown, replaceRange } from "./source.ts";

function repoDocuments(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) return repoDocuments(path);
    return name.endsWith(".md") ? [path] : [];
  });
}

const docs = repoDocuments(new URL("../../../docs", import.meta.url).pathname);
/** The editor counts a line break as one position, even when it is two bytes. */
function docOffset(text: string, index: number): number {
  return text.includes("\r\n") ? index - (text.slice(0, index).match(/\r\n/g)?.length ?? 0) : index;
}

const corpus: [string, string][] = [
  ...docs.map((path): [string, string] => [path, readFileSync(path, "utf8")]),
  ...Object.entries(FIXTURES),
  ["the repository docs, joined as a 2,000-line document", docs.map((p) => readFileSync(p, "utf8")).join("\n").split("\n").slice(0, 2000).join("\n")],
];

test("the corpus covers the repository's documents", () => {
  assert.ok(docs.length >= 20, `only ${docs.length} documents found`);
});

for (const [name, text] of corpus) {
  test(`opening and saving "${name.replace(/^.*\/docs\//, "docs/")}" without edits returns the same bytes`, () => {
    assert.equal(readMarkdown(openMarkdown(text)), text);
  });

  test(`editing one word of "${name.replace(/^.*\/docs\//, "docs/")}" changes only that word's bytes`, () => {
    const word = pickWord(text);
    if (word === null) return;
    const state = replaceRange(openMarkdown(text), docOffset(text, word.from), docOffset(text, word.to), "ZZZ");
    assert.equal(readMarkdown(state), text.slice(0, word.from) + "ZZZ" + text.slice(word.to));
  });
}

test("Windows line endings stay Windows line endings after an edit on the last line", () => {
  const text = FIXTURES["crlf from the web form"] as string;
  const end = openMarkdown(text).doc.length - 1;
  const state = replaceRange(openMarkdown(text), end, end, "!");
  assert.equal(readMarkdown(state), text.slice(0, -2) + "!\r\n");
});
