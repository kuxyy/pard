// GitHub bodies the editor must hand back byte for byte (ADR-0007). Each one is shaped like
// something real people write: Windows line endings from the web form, HTML comments from issue
// templates, agent notes with fenced code inside a <details>, tables, task lists and the rest.

export const FIXTURES: Record<string, string> = {
  "crlf from the web form": "## Steps\r\n\r\n1. Open the app\r\n2. Press **E**\r\n\r\nIt does nothing.\r\n",
  "html comments": "<!-- Describe the bug -->\nSomething broke.\n\n<!--\nmulti\nline\n-->\n\nDone.\n",
  "details with fenced code": [
    "Short summary.",
    "",
    "<details><summary>Agent notes</summary>",
    "",
    "```ts",
    "const a = <T,>(x: T) => x;",
    "if (a(1) < 2 && 3 > 1) {}",
    "```",
    "",
    "</details>",
    "",
  ].join("\n"),
  "tables": "| a | b |\n|---|:-:|\n| 1 | `x|y` |\n| long cell here | 2 |\n",
  "task lists": "- [ ] one\n- [x] two\n  - [ ] nested\n",
  "nested lists": "- a\n  - b\n    - c\n      1. d\n      2. e\n- f\n",
  "star and dash bullets": "* star\n* star two\n\n- dash\n- dash two\n\n+ plus\n",
  "raw html": '<p align="center"><img src="a.png" width="10"></p>\n\n<br>\n\n<kbd>Ctrl</kbd>+<kbd>C</kbd>\n',
  "trailing spaces and hard breaks": "line one  \nline two\\\nline three   \n\n\n\nafter blank lines\t\n",
  "no final newline": "no newline at the end",
  "empty": "",
  "only newlines": "\n\n\n",
  "emphasis styles": "__bold__ and **bold** and _it_ and *it* and ~~gone~~ and ***both***\n",
  "setext headings and rules": "Title\n=====\n\nSub\n---\n\n***\n___\n",
  "indented code and quotes": "    indented code\n\n> quote\n> > nested\n\n> - list in quote\n",
  "links and references": "[a](http://x.y 'title') <http://auto.link> ![img](p.png)\n\n[ref]: http://z.z  \"Ref\"\n",
  "lone carriage returns": "old\rmac\rstyle\n",
  "mixed endings": "unix\nwindows\r\nunix again\n",
  // eslint-disable-next-line pard/no-unbundled-glyph -- round-trip test data, never drawn: the emoji checks that bytes outside the BMP survive
  "unicode": "Ação — “quotes” 🦊 ​ zero width\n",
};

/** A word to change in `text`: where it starts and ends, or null when the text has none. */
export function pickWord(text: string): { from: number; to: number } | null {
  const match = /(?<![\w`*_<>/\\[\]()#-])[A-Za-z]{4,}(?![\w`*_<>/\\[\]()-])/.exec(text);
  return match === null ? null : { from: match.index, to: match.index + match[0].length };
}
