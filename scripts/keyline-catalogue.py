"""Writes ui/src/icons/keyline-catalogue.json: every Keyline icon in its plain stroke style, the
set a pard project or a saved view can wear (docs/design.md > Icons).

Input: `icons.json` of `@iconify-json/keyline-icons` 1.2.30 (MIT), unpacked from
`npm pack @iconify-json/keyline-icons@1.2.30` into a folder of its own. The app does not depend on
the package; run this again only to move to another Keyline release.

    /usr/bin/python3 -I scripts/keyline-catalogue.py <path>/package/icons.json ui/src/icons/keyline-catalogue.json

Each entry is `name: [stroked, filled, filled even-odd, stroked thin]`, lists of path data, the
empty lists at the end left out. Stroked paths take the width of `Icon.tsx` (2), thin ones 1.5,
as Keyline draws them.
"""

import json
import re
import sys

# The styles Keyline adds as suffixes to a name; the plain one has none.
STYLES = ("sharp-duotone", "sharp-fill", "sharp-two-tone", "two-tone", "duotone", "fill", "sharp")
ATTR = re.compile(r'([\w-]+)="([^"]*)"')


def attrs(text):
    return dict(ATTR.findall(text))


def parts(body):
    group = re.match(r"<g([^>]*)>", body)
    inherited = attrs(group.group(1)) if group else {}
    out = [[], [], [], []]
    for raw in re.findall(r"<path([^>]*)/>", body):
        a = dict(inherited)
        a.update(attrs(raw))
        d = a["d"]
        if a.get("stroke", "none") != "none":
            if a.get("fill", "none") != "none":
                raise ValueError(f"filled and stroked: {d[:40]}")
            width = a.get("stroke-width")
            if width == "2":
                out[0].append(d)
            elif width == "1.5":
                out[3].append(d)
            else:
                raise ValueError(f"stroke width {width}")
        elif a.get("fill-rule") == "evenodd":
            out[2].append(d)
        else:
            out[1].append(d)
    if re.sub(r"<path[^>]*/>|</?g[^>]*>", "", body).strip():
        raise ValueError(f"not only paths: {body[:80]}")
    while out and not out[-1]:
        out.pop()
    return out


def main(source, target):
    with open(source, encoding="utf-8") as f:
        data = json.load(f)
    icons = data["icons"]
    names = set(icons)
    plain = sorted(
        n for n in icons if not any(n.endswith("-" + s) and n[: -len(s) - 1] in names for s in STYLES)
    )
    catalogue = {n: parts(icons[n]["body"]) for n in plain}
    with open(target, "w", encoding="utf-8") as f:
        json.dump(catalogue, f, separators=(",", ":"))
        f.write("\n")
    print(f"{len(catalogue)} icons")


if __name__ == "__main__":
    main(sys.argv[1], sys.argv[2])
