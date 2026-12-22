# Design

Visual identity, themes, typography, shape, motion, icons and component measurements. The reasoning is in [ADR-0009](adr/0009-visual-identity-and-themes.md).

## Identity

- **Colors only through semantic tokens.** No component uses a literal color: it uses `bg/app`, `text/primary`, `accent` and so on. A theme is a set of values for those tokens.
- **Default theme: Pard Dark.** The Pard themes are generated from three inputs; the Ayu and Gruvbox themes also ship built in, and users can make their own (see "Themes").
- **Typography: Inter** for the UI and **Geist Mono** for code and git only. Users can change both, independently (see "Typography" and "Monospace").
- **One scale.** Type, weights, radius, motion and sizes are tokens in `ui/src/themes/scale.css`; the lints read that file, in CSS and in inline styles, so a literal type, radius, duration or easing fails the build, as does a literal height or width that has a size token (see "Shape").
- **Icons in a system of our own:** our own drawings for status, priority and the state of a check run; one family, Keyline, for the rest (see "Icons").
- Quality reference: the component measurements and states below come from a Figma Community kit, a good example of a keyboard-driven issue tracker. The kit is a reference for structure and measurements only, never for color, icons or brand.

## Figma file

- File: "Design System 00", fileKey `vKPLF40LZGyzQ6eGagLoXt`. Access is restricted to the owner. Agents only need the fileKey and an authenticated Figma MCP.
- Pages: "Design System (Dark Mode)" `8:2` (components), "App Screens" `84:3815` (full screens), "Thumbnail" `115:7668` and "To Do" `84:3796`.
- Never paste a Figma link with the `t=` parameter into the repository: it identifies who shared it.

### How to look things up

Stop at the first step that answers:

1. This document: tokens, typography and per-component measurements.
2. The node map below, to find the right component.
3. The Figma MCP, always on the component node:
   - Start with `create_session` (fileKey above and a short task description) and pass the `sessionId` to every call.
   - `get_screenshot` with the `nodeId` and `maxDimension: 512` to see the drawing.
   - `get_variable_defs` on the same node for colors and typography.
   - `get_design_context` only for measurements missing here; load the `figma-design-to-code` skill first and use `excludeScreenshot: true` on large sets.
   - Never call `get_metadata` on page `8:2` or on a whole section: the response exceeds 100,000 characters.
   - Limit: 3 calls per task. If a value is still missing, write "needs a Figma lookup: node X" and move on.
4. Without the Figma MCP (for example, a worker without access), ask the main agent for the value, with the node.

When you find a new, useful value, add it here with the date.

### Node map

| Family | Component | Set node | Useful variants |
|---|---|---|---|
| Tokens | Color palette | `11:23` | — |
| Tokens | Typography | `11:24` | — |
| Tokens | Shadows | `14:136` | — |
| Buttons | Buttons | `16:114` | Primary M `20:764`, Secondary M `26:288`, Tertiary S `94:3333`, destructive M `34:487`, disabled XS `96:6124`, focus Secondary `26:298` |
| Buttons | Icon button 28 × 28 | `28:989`, `34:421`, `60:1794`, `66:2680`, `65:2533` | Default and Hover |
| Fields and menus | Text field | `11:130` | Default `11:129`, Placeholder `20:747`, Hover `11:128`, Focus `11:127` |
| Fields and menus | Select | `14:344` | Default `14:335`, Hover `14:334`, Open `14:333` |
| Fields and menus | Menu option | `14:100` | Default `14:94`, Hover `14:95`, selected `14:96` and `14:97` |
| Fields and menus | Simple menu | `14:139` | open example `14:270` |
| Fields and menus | Menu with search | `40:1597` | Default `40:1570`, Searching `40:1569`, No Results `40:1568` |
| Fields and menus | Property menus (status, priority, assignee, label, date, more) | `75:2342`, `77:2802`, `77:2914`, `81:2213`, `81:2606`, `81:2640` | with checkbox `78:3010` |
| Fields and menus | Toggle | `22:1232` | off `22:1231`, on `22:1229` |
| Fields and menus | Checkbox | `62:1964` | unchecked `62:1963`, checked `62:1962` |
| Fields and menus | Text and link editor | `84:3557` | Text Editor `84:3694`, Link Editor `84:3794` |
| Command palette | Palette | `19:739` | Default `19:731`, Search `19:730` |
| Command palette | Palette rows | `19:361` | option `19:359`, hover `19:360`, subsection `19:404`, divider `19:401` |
| Tooltip and keys | Tooltip | `22:2058` | plain `22:2056`, with keys `22:2057`, sequence `26:311` |
| Tooltip and keys | Key | `19:534` | 16, 17 and 20 px: `40:1111`, `22:2031`, `19:341` |
| Lists and rows | Issue row | `62:2105` | Default `62:2104`, Hover `62:2102`, checked `62:2103` |
| Lists and rows | Group header | `60:1809` | — |
| Lists and rows | Sub-issue and activity | `109:5913`, `82:2841`, `109:6354`, `113:6259` | — |
| Navigation | Sidebar | `34:686` | item `28:329`, submenu `28:362` |
| Navigation | Top bar | `60:1625` | — |
| Navigation | Filters and view | `38:741`, `22:2011`, `26:308`, `86:2947` | — |
| Detail | Issue page | `88:3086` | right panel `88:3989`, header `88:3184` |
| Detail | Property chips (24 px) | `68:2782`, `68:2908`, `68:3080`, `68:3115`, `69:1852` | — |
| Full screens | page `84:3815` | list `84:3817`, palette `84:3840`, open filter `84:3852`, new issue `96:4315`, issue page `96:6792` | — |

## Semantic tokens

The list of color tokens is `COLOR_TOKENS` in `ui/src/themes/tokens.ts`; the role of each, as the theme editor shows it, is `TOKEN_GROUPS` in `ui/src/themes/appearance.ts`. A token `bg/app` is the CSS variable `--bg-app`. Every token is opaque `#RRGGBB` except `overlay` (`#RRGGBBAA`).

### Pard themes (the default)

Pard Dark (default), Pard Light, Pard Ember (dark) and Pard Tide (light). Their values are `ui/src/themes/pard-*.json`, and those files are the source: each is `generateTheme` applied to its entry in `presets.json`. Never edit one by hand; a test fails and prints the content to paste. The engine's default theme name and the window background in `tauri.conf.json` follow Pard Dark.

**The generator** (`ui/src/themes/generate.ts`; its header holds the formulas and tables) builds every token from a base color, an accent, a contrast from 0 to 100 and a kind, in CIE LCH:

- The base is the panel color, clamped to stay very dark or very light and near neutral. Everything else takes its hue with little chroma.
- Surfaces are lightness offsets from the base that barely grow past contrast 30: `bg/app` is the darkest, and elevated, menu, hover and active step away from the panel. `bg/selected` is the only accent tint, and `bg/selected-rest` is the same tint dimmed, halfway to the panel (see "Selection").
- Three border levels keep growing with contrast; none is visible at contrast 0.
- Four text levels, and a fifth for the sidebar. Primary, secondary and muted are moved until they read at 4.5:1 (muted on every surface in "Quiet text" below); `text/faint` is decoration; `text/nav` is the sidebar's resting text, derived from muted (see "Sidebar text" below).
- The accent's lightness moves only as far as a label on it (4.5:1) and the focus ring on `bg/app` (3:1) require; `danger` likewise, at 4.5:1 as error text on `bg/app` and `bg/menu`.
- Status, priority and check icons take one hue per family, moved until 3:1 on every background they sit on.
- The eight `hue/*` tokens (red to pink), which color a project's or a view's icon, are a family hue each, moved in lightness only until 3:1 on every background an icon sits on (the app, the panel, menus, hover, active and both selection tones). The values follow `derive.ts`. A test holds built-in and generated themes to 3:1; imported themes are not held to it, as with check icons.

A test runs the generator over a grid of its whole input range and checks every theme for AA (`ui/src/themes/generate.test.ts`).

### Tokens added with the visual foundation (2026-12-14)

A theme written before these existed gets them from its own tokens (`ui/src/themes/derive.ts`); the same rule wrote them into the Ayu and Gruvbox files.

| Token | Use | Derived as |
|---|---|---|
| `bg/menu` | Menus, popovers, the command palette and the new-issue dialog (the Appearance dialog is on `bg/elevated`) | `bg/elevated` |
| `bg/active` | Current or hovered sidebar item, pressed control | halfway from `bg/hover` to `bg/selected` |
| `bg/selected-rest` | A selection at rest: the row, card or option that is selected while the pointer is elsewhere (see "Selection") | halfway from `bg/panel` to `bg/selected` |
| `bg/hover-menu` | Highlighted menu item | `bg/hover` |
| `border/subtle` | Panel edge, cards, separators | halfway from `bg/panel` to `border/default` |
| `text/prose` | The body of rich text: descriptions, comments, release notes (2026-12-18, owner); headings, bold and code stay `text/primary`, so what matters reads first | halfway from `text/secondary` to `text/muted`; where that is under 4.5:1 on `bg/app`, `bg/panel`, `bg/elevated` or `bg/hover`, the nearest lightness that reaches it |
| `text/faint` | Placeholders, disabled items and separators; never text to read | `text/muted`, a quarter of the way to `bg/app` |
| `text/nav` | The sidebar's resting text (2026-12-17, owner), read on `bg/app` only; see "Sidebar text" | `text/muted`, 16% of the way to `bg/app`; where that is under 4.5:1 on `bg/app`, the nearest lightness that reaches it; never stronger than `text/muted` |
| `text/link` | Links | `accent`, moved until 4.5:1 on `bg/app` and `bg/panel` |
| `accent/hover` | Hovered primary action | `accent`, lighter in dark themes, darker in light ones |
| `overlay` | Scrim behind a dialog | black, weaker in light themes |

### Ayu and Gruvbox

Verified against the sources on 2026-12-09. Values marked * are derived (see below); every other value is a source color.

| Token | Use | Ayu Dark | Ayu Mirage | Ayu Light | Gruvbox Dark | Gruvbox Light |
|---|---|---|---|---|---|---|
| `bg/app` | Window and sidebar | `#10141C` | `#242936` | `#FCFCFC` | `#282828` | `#FBF1C7` |
| `bg/panel` | Content card | `#0D1017` | `#1F2430` | `#F8F9FA` | `#1D2021` | `#F2E5BC` |
| `bg/elevated` | Cards, fields, group header | `#141821` | `#282E3B` | `#FFFFFF` | `#32302F` | `#F9F5D7` |
| `bg/hover` | Row or item under the cursor | `#1E242E`* | `#343C4F`* | `#E8EAED`* | `#3C3836` | `#EBDBB2` |
| `bg/selected` | A selected row or item lit up under the pointer | `#262D3A`* | `#3D475E`* | `#D9DEE2`* | `#504945` | `#D5C4A1` |
| `bg/selected-rest` | A selected row or item at rest | `#1A1F29`* | `#2E3647`* | `#E9ECEE`* | `#373533`* | `#E3D5AF`* |
| `text/primary` | Main text | `#BFBDB6` | `#CCCAC2` | `#4B5055`† | `#EBDBB2` | `#3C3836` |
| `text/secondary` | Supporting text, metadata | `#9D9FA5`† | `#BFC2C6`† | `#525963`† | `#D5C5AF`† | `#514740`† |
| `text/muted` | Quiet text: navigation, counts, dates (see "Quiet text") | `#8A94AA`* | `#ABB5C9`* | `#576373`* | `#C5B7AB`* | `#5E503D`* |
| `text/nav` | The sidebar's resting text (see "Sidebar text") | `#768093`* | `#959FB1`* | `#6B7583`* | `#ACA096`* | `#776A53`* |
| `border/default` | Dividers, outlines | `#1B1F29` | `#171B24` | `#EAEDEF`* | `#3C3836` | `#EBDBB2` |
| `border/strong` | Field outline | `#2E3645`* | `#47536C`* | `#C9D0D6`* | `#504945` | `#D5C4A1` |
| `accent` | Primary action, focus, selection | `#E6B450` | `#FFCC66` | `#F29718` | `#FABD2F` | `#D79921` |
| `accent/text` | Text on the accent | `#10141C` | `#242936` | `#0D1017` | `#282828` | `#282828` |
| `danger` | Destructive action, error | `#D95757` | `#FF6666` | `#D03A3A`* | `#FD6352`* | `#9D0006` |
| `danger/text` | Text on `danger` (destructive button label) | `#10141C` | `#242936` | `#FCFCFC` | `#1D2021` | `#FBF1C7` |
| `status/backlog` | Status icon | `#5A6378` | `#707A8C` | `#828E9F` | `#7C6F64` | `#A89984` |
| `status/todo` | Status icon | `#BFBDB6` | `#CCCAC2` | `#5C6166` | `#EBDBB2` | `#3C3836` |
| `status/in-progress` | Status icon | `#FFB454` | `#FFCD66` | `#EBA400` | `#FABD2F` | `#B57614` |
| `status/done` | Status icon | `#70BF56` | `#87D96C` | `#6CBF43` | `#B8BB26` | `#79740E` |
| `status/canceled` | Status icon | `#5A6378` | `#707A8C` | `#828E9F` | `#7C6F64` | `#A89984` |
| `priority/urgent` | Priority icon | `#FF5566`* | `#F27983` | `#FF7383` | `#FD6352`* | `#9D0006` |
| `priority/high` | Priority icon | `#FF8F40` | `#FFA659` | `#FA8532` | `#FE8019` | `#AF3A03` |
| `priority/medium` | Priority icon | `#92949A`* | `#A3A6AA`* | `#6B737D`* | `#A89984` | `#665C54` |
| `priority/low` | Priority icon | `#5A6378` | `#707A8C` | `#828E9F` | `#7C6F64` | `#A89984` |
| `check/success` | Checks and runs | `#70BF56` | `#87D96C` | `#408F01`* | `#B8BB26` | `#757005`* |
| `check/failure` | Checks and runs | `#FF5566`* | `#F27983` | `#D64E62`* | `#FE6453`* | `#9D0006` |
| `check/running` | Checks and runs | `#73B8FF` | `#80BFFF` | `#3E81C3`* | `#83A598` | `#076678` |
| `check/skipped` | Checks and runs | `#5A6378` | `#707A8C` | `#828E9F` | `#7C6F64` | `#A89984` |
| `check/queued` | Checks and runs | `#FFB454` | `#FFCD66` | `#A87402`* | `#FABD2F` | `#996101`* |
| `pr/merged` | Merged pull request | `#D2A6FF` | `#DFBFFF` | `#7E52B5`* | `#D3869B` | `#8F3F71` |

`check/skipped` and `check/queued` were added on 2026-12-09 for the skipped and queued check icons.

**Text levels in order (2026-12-14).** Values marked † were moved, by OKLCH lightness only, keeping hue and chroma: once `text/muted` became readable text that passes AA on every row surface, `text/secondary` fell below it in the hand-made themes, and in Ayu Light `text/primary` fell below `text/secondary`. Each moved to the first lightness where primary > secondary > muted > faint holds on every row surface and `text/secondary` passes AA there (test: `keeps its text levels in order on every row surface` in `ui/src/themes/themes.test.ts`). Ayu Light `text/primary` `#5C6166` → `#4B5055`; `text/secondary` Ayu Dark `#92949A` → `#9D9FA5`, Ayu Mirage `#A3A6AA` → `#BFC2C6`, Ayu Light `#6B737D` → `#525963`, Gruvbox Dark `#A89984` → `#D5C5AF`, Gruvbox Light `#665C54` → `#514740`. `priority/medium` keeps its earlier color.

**Check icons.** A check icon carries meaning, so `check/success`, `check/failure`, `check/running` and `check/queued` reach 3:1 (WCAG 1.4.11) on `bg/app`, `bg/hover`, `bg/selected`, `bg/selected-rest` and `bg/elevated`, where the PR rows, linked checks and run badges put them. Where the source color fell short (2026-12-12), only its OKLCH lightness moved, keeping hue and chroma, to the first value that passes: Ayu Light `check/success` `#6CBF43` → `#408F01`, `check/failure` `#FF7383` → `#D64E62`, `check/running` `#478ACC` → `#3E81C3`, `check/queued` `#EBA400` → `#A87402`; Gruvbox Dark `check/failure` `#FD6352` → `#FE6453`; Gruvbox Light `check/success` `#79740E` → `#757005`, `check/queued` `#B57614` → `#996101`. The status and priority tokens that shared those colors keep them. `check/skipped` is the quiet "nothing ran" sign and keeps the source color, below 3:1. A test checks these pairs for the built-in and generated themes; imported themes are not held to them. `danger/text` was added on 2026-12-09: `accent/text` on `danger` failed AA in both Gruvbox themes.

**Sidebar text** (2026-12-17, owner). The sidebar's text at rest is `text/nav`, one step quieter than `text/muted`, which the rest of the app keeps. It is derived (`ui/src/themes/derive.ts`, and the generator uses the same function): `text/muted` mixed 16% toward `bg/app`, and where that falls under 4.5:1 on `bg/app`, the nearest lightness that reaches 4.5:1. It is never stronger than `text/muted`, and a theme saved before it existed gets it from its own (possibly lifted) muted text. `text/nav` is held to `bg/app` only (`REQUIRED_PAIRS`); wherever sidebar text sits on another surface (hovered, expanded, current) it uses `text/muted` or `text/primary`, which hold AA there. Values on `bg/app` (contrast of `text/nav`, beside `text/muted`): Pard Dark `#818284` 5.17 (6.98), Pard Light `#6C6C6E` 4.56 (5.90), Pard Ember `#928B87` 5.68 (7.66), Pard Tide `#676D6F` 4.52 (5.83), Ayu Dark 4.64 (6.06), Ayu Mirage 5.45 (7.05), Ayu Light 4.55 (5.95), Gruvbox Dark 5.77 (7.54), Gruvbox Light 4.66 (6.88). The light themes sit on the 4.5:1 floor; the dark ones are the plain 16% mix.

**Quiet text** (2026-12-14, owner). `text/muted` is text people read, so it reaches 4.5:1 on `bg/app`, `bg/panel`, `bg/hover`, `bg/selected`, `bg/selected-rest`, `bg/menu` and `bg/hover-menu` in every theme, built in, generated or imported (`MUTED_BACKGROUNDS` in `ui/src/themes/contrast.ts`). Decoration is `text/faint`; a test keeps placeholders, disabled items and separators on it. In Ayu and Gruvbox only the OKLCH lightness of the source color moved, keeping hue and chroma, to the first value that passes: Ayu Dark `#5A6378` → `#8A94AA`, Ayu Mirage `#707A8C` → `#ABB5C9`, Ayu Light `#828E9F` → `#576373`, Gruvbox Dark `#7C6F64` → `#C5B7AB`, Gruvbox Light `#A89984` → `#5E503D`. `bg/selected` sets all five, and since `text/secondary` is not held to it, quiet text now stands out more than `text/secondary` in Ayu Mirage, Ayu Light and both Gruvbox themes. `status/backlog`, `status/canceled`, `priority/low` and `check/skipped` keep the source color.

**Focus ring.** The focus ring stays `accent` in every theme, by the owner's decision on 2026-12-09, after seeing it applied. In Ayu Light (2.22:1) and Gruvbox Light (2.19:1) it is below the 3:1 WCAG asks of non-text indicators; the contrast test exempts this pair in place, with this reason.

### Where the values come from

**Ayu:** the `ayu` npm package 9.1.0 (repository `ayu-theme/ayu-colors`, MIT), read from the resolved `dist/generated/{dark,mirage,light}.js`.

- `bg/app` = `editor.bg`, `bg/panel` = `ui.bg`, `bg/elevated` = `ui.panel.bg` (dark themes) or `ui.popup.bg` (light). In Ayu Dark and Mirage, `ui.popup.bg` is darker than the editor, so menus would sink into the window.
- `text/primary` = `editor.fg`, `text/muted` = `ui.fg`, `border/default` = `ui.line`, `accent` = `common.accent.tint`, `danger` = `common.error`.
- `status/in-progress` and `check/queued` = `syntax.func`. `status/done` and `check/success` = `vcs.added`. `priority/urgent` and `check/failure` = `vcs.removed`. `priority/high` = `syntax.keyword`. `check/running` = `vcs.modified`.
- \* Derived (interpolated, not in the source):
  - `bg/hover`, `bg/selected` and `border/strong` are the hue of `ui.selection.active` (`#475266` Dark, `#637599` Mirage, `#6B7D8F` Light) flattened over `bg/app`. The opacity is 25%, 40% and 55% in the dark themes and 14%, 24% and 35% in Light.
  - `text/secondary` mixes `editor.fg` and `ui.fg`: 55% fg in Dark and Mirage, 60% in Light.
  - Ayu Light `border/default` is `ui.line` (`#6B7D8F` at 12%) flattened over `bg/app`.
- Priority has a hue only where it asks for attention (owner, 2026-12-10): `priority/medium` = `text/secondary` in every theme and `priority/low` = the source color of `text/muted` (in the Pard themes, `text/muted` itself); high and urgent keep their colors.
- Ayu Dark `priority/urgent` and `check/failure` are `#FF5566`, a stronger red than the source's `vcs.removed` (`#F26D78`), chosen by the owner on 2026-12-09 after comparing three options side by side: the source red read as weak next to the green and blue.
- Ayu Light `danger` is `#D03A3A`, a darker `common.error` (`#E65050` is 3.64:1 as error text). It is the lightest red that passes AA, chosen by the owner on 2026-12-09 from four options. On it the button label is light (`danger/text` = `#FCFCFC`, 4.71:1).
- `accent/text`: the source's `common.accent.on` fails AA on the accent (3.3, 4.4 and 3.2), so the dark themes use `bg/app` and Light uses `#0D1017`.

**Gruvbox:** `colors/gruvbox.vim` in `morhetz/gruvbox` (MIT). The dark theme uses the `bright_*` colors and the light theme the `faded_*` colors, as the original does at medium contrast. `bg/panel` uses `bg0_hard` in Dark and `bg0_soft` in Light, and `bg/elevated` uses `bg0_soft` in Dark and `bg0_hard` in Light, so the panel recedes and menus come forward. One exception in Gruvbox Dark: the red (`danger`, `priority/urgent`, `check/failure`) is `#FD6352`, a lighter `bright_red`, because `#FB4934` is 4.29:1 as error text on `bg0`. Chosen by the owner on 2026-12-09 from three options; it is about 5:1. Two exceptions in Gruvbox Light, both for AA:

- `text/secondary` is `dark3` (`#665C54`), because `fg4` (`#7C6F64`) is 4.29:1 on `bg0`.
- `accent` is `neutral_yellow` (`#D79921`) with `dark0` text, because no Gruvbox color reaches 4.5:1 on `faded_yellow` (the best is 4.35).

**Corrected from the earlier draft (Ayu Dark).** The earlier values came from Ayu 8:

| Token | Was | Now |
|---|---|---|
| `bg/app` | `#0B0E14` | `#10141C` |
| `bg/elevated` | `#131721` | `#141821` |
| `bg/hover` | `#1A1F29` | `#1E242E` |
| `bg/selected` | `#232937` | `#262D3A` |
| `text/secondary` | `#8A8F98` | `#92949A` |
| `text/muted`, `status/backlog`, `status/canceled` | `#565B66` | `#5A6378` |
| `border/default` | `#1F2430` | `#1B1F29` |
| `border/strong` | `#2D3340` | `#2E3645` |
| `accent/text` | `#0B0E14` | `#10141C` |
| `status/done`, `check/success` | `#7FD962` | `#70BF56` |

Every Gruvbox Dark value matched the source; the red was then lightened for AA (see "Where the values come from").

### Contrast (WCAG AA)

| Theme | `text/primary` on `bg/app` / `bg/elevated` | `text/secondary` on `bg/app` / `bg/elevated` |
|---|---|---|
| Ayu Dark | 9.81 / 9.45 | 6.08 / 5.86 |
| Ayu Mirage | 8.85 / 8.29 | 5.94 / 5.56 |
| Ayu Light | 6.10 / 6.26 | 4.68 / 4.80 |
| Gruvbox Dark | 10.75 / 9.57 | 5.30 / 4.72 |
| Gruvbox Light | 10.22 / 10.53 | 5.74 / 5.92 |

All pass 4.5:1. Pairs outside the required set that fail, still open:

- `accent` as a focus ring on `bg/app` (3:1 for non-text): Ayu Light 2.22, Gruvbox Light 2.19. Accepted (see "Focus ring" above).
- Destructive button label: fixed by `danger/text` (lowest is now Gruvbox Dark, 4.75).
- `danger` as error text on `bg/app`: fixed in Ayu Light (`#D03A3A`, 4.71) and Gruvbox Dark (`#FD6352`, 4.97).
- `text/secondary` on `bg/selected`: Mirage 3.80, Light 3.54, Gruvbox Dark 3.17, Gruvbox Light 3.80.

`text/muted` passes on every surface it sits on (see "Quiet text"). The pairs a theme must pass are `REQUIRED_PAIRS` in `ui/src/themes/contrast.ts`; the app checks them on every stored and imported theme.

## Themes

- A theme is a JSON file with a value for every color token, plus a name and a kind (light or dark). Shadows, type, radius and motion are not part of it.
- Built in: Pard Dark (default), Pard Light, Pard Ember, Pard Tide, Ayu Dark, Ayu Mirage, Ayu Light, Gruvbox Dark and Gruvbox Light.
- Users can make a theme, duplicate one, edit its values in Appearance or import a JSON file. The app rejects a theme with a missing token or contrast below AA, naming the token that failed.
- User themes live in `state.db`. One saved before a token existed, or a JSON file of that format being imported, is completed by derivation (see "Tokens added with the visual foundation"), its `text/muted` lightened or darkened until it reads (see "Quiet text"), and it is never rejected for a value so made.
- **Generator editor** (2026-12-14): "New theme" asks for a mode, a base color, an accent and a contrast, previewing the whole window. The inputs are saved with the theme (`generator`), so reopening it shows the controls, and duplicating a Pard preset brings its own. "Advanced" holds the color by color editor: a color edited there detaches the theme from the generator, which the screen says (with a button to use the generator again), and saving drops the inputs. The engine stores the inputs and computes nothing.
- In Figma, the color collection has one mode per built-in theme, so every screen can be previewed in every theme.

## Typography

Default: **Inter** (variable, with optical sizes) for the UI and **Geist Mono** for code, both SIL Open Font License 1.1 and bundled with the app.

Users pick, independently, the **UI font** and the **mono font**: the bundled Inter, Geist and Geist Mono, or any font installed on the system, listed by the engine. In the UI the fonts are two tokens (`font/ui` and `font/mono`), swapped like the color tokens. Row, button and field heights don't change with the font; only the text inside them does, so no screen breaks.

Each style has four variables, `--type-<style>-size`, `-line`, `-weight` and `-tracking`; the values are in `ui/src/themes/scale.css`.

| Style | Use |
|---|---|
| `micro` | The smallest labels and badges |
| `meta` | Metadata, hints, pills, key chips, tooltips |
| `control` | Buttons |
| `ui` | The default: rows, menus, fields |
| `ui-strong` | Sidebar items, selects |
| `ui-multiline` | UI text that wraps, Markdown code blocks and tables |
| `id` | Issue ids and numbers, in the UI font |
| `body` | Reading text: descriptions and comments |
| `section` | Section headings, the brand, empty-state titles |
| `title` | Page and issue titles |
| `wordmark` | App name on the sign-in screen |
| `h1`, `h2`, `h3` | Headings inside rendered Markdown only |

Single-property tokens include `--type-glyph-line` (a glyph centered in its box), `--type-tagline-size` (the sign-in header) and `--type-device-code-tracking` (the sign-in code).

Weights: `--weight-regular` 450, `--weight-medium` 500, `--weight-semibold` 600 (titles and section headings). Numbers that align take `.num`, ids take `.id`. ESLint `pard/no-literal-type` flags a size, weight, line height, tracking or `font` shorthand not taken from these tokens.

## Markdown editor

Everywhere the user writes (an issue's description, a comment, a review, release notes) is one `<MarkdownEditor>` (`ui/src/editor/`, CodeMirror 6, [ADR-0007](adr/0007-documents-as-markdown-in-repo.md)). The text is the Markdown source and is never rewritten: marks (`#`, `**`, `[](…)`, `>`) hide away from the cursor and show in the construct or line it is in. It is drawn in the reading style of `.markdown` (same type tokens and colors, so reading to editing does not move a line); code takes `.code` and `.code-block`, on `bg/active` in `text/primary`, with the `syntax/*` tokens. Raw HTML and comments stay as dimmed source. A comment box is one line at rest and grows to 12 lines, then scrolls inside; its focus is the card's border turning to `accent`. An issue's or a pull request's title and description edit where they are read (`ui/src/editor/EditableText.tsx`): the editor is the `inline` variant, with no border, background or padding, the reading view's left edge, type and measure, and as tall as its text, so nothing moves and the status row stays; a click puts the cursor where it landed, `E` starts at the title, Enter moves to the description, `Ctrl/Cmd+Enter` saves both and Esc leaves (asking first when text would be lost). Save and Cancel appear below in the tertiary tone. A pull request offers it only once its description is known.

## Code in rich text

(2026-12-18, owner) Code in a GitHub body, a command, a function name or a fenced block, sits one layer above the prose so it reads at a glance, by luminosity rather than a new hue: the prose is `text/prose`, a step quieter, and code is `text/primary` on a `bg/active` fill with no outline (inline code with the key radius, a block with the code radius). The same fill holds on the panel, a comment's card and a `<details>`, so `bg/active` is one of the `SYNTAX_BACKGROUNDS`. Titles keep their backticks as typed. Blockquotes are `text/muted`.

## Monospace

Code in a fenced block is colored by `rehype-highlight` from the fence's language (never guessed) through the `syntax/keyword`, `syntax/string`, `syntax/number`, `syntax/function`, `syntax/type` and `syntax/comment` tokens: every theme has them, and each reaches 4.5:1 on `bg/app`, `bg/panel`, `bg/elevated` and `bg/hover`, the surfaces a block sits on (older themes get them from `derive.ts`). A `<details>` in rich text shows a chevron before its summary and indents its content under the summary's words.

Monospace means "this is literally code or git". Issue ids, numbers, dates, durations and keys stay in the UI font. The utilities in `ui/src/base.css` are the only way in: `.code`, `.code-block`, `.sha`, `.branch` and `.diff` (Markdown code and the sign-in code are styled in that file too). ESLint `pard/mono-only-for-code` flags `var(--font-mono)` anywhere else, inline styles included; each use in `base.css` carries an `eslint-disable-next-line` with its reason.

Only the two bundled faces ever paint (2026-12-17). Appearance checks the same way (`themes/font-paints.ts`) that a chosen font paints in the window, says so when it does not, and does not save it. Three things could let a system face (Arial, Liberation Sans, DejaVu) through, and each has one owner: a form control takes its own system face unless told otherwise, so `ui/src/base.css` has one reset making `button`, `input`, `textarea`, `select` and `optgroup` inherit family, size, weight, line height and tracking (`font-family: inherit` passes `pard/no-literal-colors-*`); a character outside the bundled subsets is drawn by the system, because `@fontsource-variable` splits each family by unicode-range and has no arrows, return or command sign (`→ ← ↵ ⌘`), so text in the source uses an icon for them, `ui/src/shortcuts/key-glyphs.ts` does it for key chips, and ESLint `pard/no-unbundled-glyph` reads the subsets' ranges from the package and flags any other character in a string, template or JSX text; and a family name that matches no loaded face (`Inter Variable`, `Geist Mono Variable` are the names fontsource registers). `ui/e2e/fonts.spec.ts` asks Chromium, through the DevTools Protocol, and WebKit (the Tauri window on Linux is WebKitGTK; it has no such API, so `e2e/font-probe.ts` checks that every `@font-face` of the family covering the text is `loaded` and that the text's widths in `"<family>", monospace` and `serif` differ from the bare fallbacks) which face painted every text on every screen, and fails on any face that is not a bundled web font (the machine's own Inter or Geist counts as a leak too: `isCustomFont` must be true) or on Geist Mono outside the utilities above.

## Shape

Corners come from one radius scale in `scale.css`:

| Token | Use |
|---|---|
| `--radius-key` | Key chips, checkboxes, inline code |
| `--radius-code` | Code blocks |
| `--radius-row` | Rows and controls |
| `--radius-card` | Cards |
| `--radius-surface` | The content card, menus, popovers, dialogs |
| `--radius-full` | Pills, primary and secondary buttons |

`0` and `50%` are allowed. ESLint `pard/no-literal-shape` flags any other radius, any `box-shadow` that is not a shadow token and any `filter: drop-shadow()`. Fixed sizes (rows, controls, icons, avatars, the panel inset) are `--size-*` and `--layout-*` tokens in the same file. ESLint `pard/no-literal-size` flags a `height`, `width`, `block-size`, `inline-size` (or their `min-`/`max-` forms) whose whole value equals a `--size-*` token; spacing, other sizes and terms inside `calc()`, `min()`, `max()` or `clamp()` are not checked. A value that only happens to match keeps its literal, with an `eslint-disable-next-line` saying what it is. All the scale lints read inline styles in TS and TSX too (`ui/eslint/style-adapter.js`).

## Selection

Anything selected (the focused or checked issue row, a board card, a checked Inbox row, a pull request, release or Actions row, an active menu option, a Sources row, a miniature row in Appearance) rests in `bg/selected-rest` and lights up to `bg/selected` while the pointer is on it, then dims back (see "Selection glow" in Motion). A CSS rule paints `var(--bg-selected)` only inside a `:hover` selector (a test, `ui/src/selection-glow.test.ts`); the resting rule paints `var(--bg-selected-rest)`. The ring that marks the focused row while rows are checked is unchanged.

## Motion

On Linux WebKit, vertical mouse wheel steps ease over `--duration-wheel` (200 ms). Each contributes its own smoothstep curve, so a burst stays continuous. Reversing direction cancels the pending movement. Fine input, horizontal gestures, modifiers and reduced motion use native scrolling. Reading panes use an opaque panel background and `will-change: scroll-position`.

Times and easings are tokens in `scale.css` (`--speed-*`, `--duration-*`, `--delay-*`, `--ease-*`, and the `--scale-from-*` a surface grows from); ESLint `pard/no-literal-motion` flags a literal one. The `--ease-spring-*` curves are springs sampled as `linear()`, with a cubic-bezier fallback. The shared recipes are in `ui/src/base.css` ("Surfaces and motion"); a component takes a class and, to leave with motion, `data-state` with `use-presence.ts`.

- **Surface** (`.surface`: menus, popovers, select lists, tooltips, the context menu, the palette): fades in fast while it grows from its trigger's corner with the enter spring; leaves faster, shrinking back. What a button opens is placed by one rule, `placeBox` (`ui/src/screens/select-menu.ts`), applied by `usePlacement` (`use-popover.ts`): 4 px under the button, its left or right edge on the button's, above it when it does not fit below and there is more room above, inside the window's 8 px margins (a taller one scrolls), placed again on resize, and growing from the button's middle. Only positioning code sets that origin (ESLint `pard/surface-origin`). The command palette leaves a step smaller than a menu. A submenu opens with no motion and leaves with its menu.
- **Dialog** (`.dialog` with `.scrim`): the dialog grows with its own spring; the scrim fades in over a longer time than it fades out. `use-dialog-presence.ts` gives each opening fresh state.
- **Tooltip:** waits `--delay-tooltip` on hover; a neighbour hovered within `--delay-tooltip-streak` shows at once, without motion (`tooltip-streak.ts`).
- **Collapse** (`.collapse`): a region that opens and closes in height.
- **Hover** (`.hoverable`): the highlight comes at once and fades out.
- **Sidebar hover** (`--duration-nav-in` 140 ms in, `--duration-nav-out` 240 ms out, along `--ease-out-quad`): `background-color` and `color` of a sidebar item or icon button ease to the current page's look and back; the destination state's duration rules, as in the selection glow. The current page changing (a key, a click) fades the new one in and the old one out the same way, which reads as one hand-over, not lag; the first paint has nothing to ease from. With reduced motion it changes at once.
- **Selection glow** (`--speed-quick` up, `--duration-glow-out` (450 ms) down, both along `--ease-out-quad`): a selected row, card or option rests in `bg/selected-rest` and lights up to `bg/selected` within 100 ms of the pointer arriving, then dims back slowly, over 450 ms, when it leaves. The resting rule carries the slow transition and the `:hover` rule overrides its duration with the quick one, since the destination state's transition is the one in effect. The pills of an issue row follow the same colors and timings (`--row-bg`). With reduced motion it changes at once.
- **Row pills spreading** (`--duration-spread-out` 550 ms along `--ease-in-out-quad` opening, `--speed-slow` 350 ms along `--ease-out-quad` closing, `--delay-stagger-step` 45 ms between pills; 2026-12-18, owner): the stacked pills of an issue row open as a cascade, a chain from left to right: the leftmost pill starts first and each next one starts a step later, without waiting for the one before to finish. Closing mirrors it from right to left: the rightmost pill leaves first and the others fold onto it, each a step later. The delays are `--delay-open` (from the left) and `--delay-close` (from the right), set per pill in `IssueList.css` from the measured place in the chain; the soft left edge fades with the pills and the row stays unclipped until the last has closed. Only `transform` (pills) and `opacity` (the soft edge) move, so a hover lays nothing out and the compositor can run it at the display's refresh rate; each pill keeps its natural width and `useStackedPills` (`stack-layout.ts`) measures the widths and writes each pill's stacked offset. The destination state's transition rules, so the opening one sits on the `:hover` and `:focus-within` rule. With reduced motion it changes at once. Proof of the frame pacing in the real WebKitGTK window (never in the suite): `/usr/bin/python3 -I scripts/proof/webkitgtk-frames.py`.
- **Reduced motion:** every transition sits under `prefers-reduced-motion: no-preference`; with reduced motion, states change at once.

## Icons

What makes the icons of the reference product stand out is the **system**, not any single drawing: status as a circle that fills as the issue moves forward, priority as signal bars, urgent as a square with an exclamation mark, all at 16 px with the same stroke and color by meaning. Each drawing is protected work; the idea is not. So we rebuild the same process with our own look:

- **One family, Keyline** (2026-12-17, owner; it replaces Lucide and Octicons, and the 16 px rule of 2026-12-16): every icon that is not one of our own drawings is a Keyline Icons drawing (`@iconify-json/keyline-icons` 1.2.30, MIT), in its plain stroke style, copied unscaled: 24 px viewBox, stroke 2, round caps and joins. All of them go through one base component (`ui/src/icons/Icon.tsx`) with the path data in `ui/src/icons/keyline.ts`.
- **Ink about the size of the text:** an icon beside 11 to 13 px text has a 14 px box (`--size-icon`), so its drawing is about 12.8 px (a pull request or a workflow 11.7 px, a flat `terminal` 10.5 px by its largest side). This holds in the sidebar (the pages, the Projects and the footer utilities) as everywhere else; the brand mark is a logo and keeps its own size. Where a 16 px slot aligns a column (a list row, the sidebar), the slot stays and the 14 px drawing is centered in it, so the text does not move. A chevron or a tiny mark inside a small box (the 10 px check) may be smaller. `ui/e2e/icons-and-selection.spec.ts` measures the ink of every sidebar icon.
- **Color always from tokens** (`status/*`, `priority/*`, `check/*`).
- **Our own drawings** for the concepts at the heart of the app: status (backlog, todo, in progress with a fill per fraction, done, canceled, duplicate), priority (none, low, medium, high, urgent) and checks (success, failure, running, skipped, queued).
- **Keyline** for actions, navigation and GitHub things (the four pull request states, branch, release, workflow, run): the set has `git-pull-request`, `git-pull-request-draft`, `git-pull-request-closed` and `git-merge`, told apart without color. Kept as they are, not Keyline: the pard mark, the GitHub mark (an Octicon, MIT, GitHub Inc.), the empty-state drawing and the progress rings. The command palette keeps its own 16 px line drawings but for the sync cloud, which is the sidebar's.
- **No vector copied from the kit.** The kit is only used to list which concepts exist.
- **Project and view icons: the whole Keyline set** (2026-12-19, owner): a pard project or a saved view wears any drawing of Keyline's plain stroke style, kept by its Keyline name. The path data is generated into `ui/src/icons/keyline-catalogue.json` by `scripts/keyline-catalogue.py` (still no dependency on the package) and loads on its own chunk after the first paint; a drawing `keyline.ts` already holds is drawn from there. The picker (`IconPicker.tsx`) is a search field over an eight-column grid that draws only the rows in sight. With nothing typed it shows sections under a heading (`meta`, `text/muted`, not sticky): `Suggested` (40 icons, `FEATURED_ICONS`), then 21 groups (`icon-groups.json`) that hold every icon once, the groups and the icons in each ordered by how likely a project or view is to wear them; a search is one flat grid, best match first, ties in that order. Above the search, nine round swatches (2026-12-21, owner) pick the color the icon is drawn in: `No color` (outlined, the default), then the eight `hue/*`; the chosen one has a ring, and picking one keeps the panel open (`ColorSwatches.tsx`). The panel is fixed and placed from its button, so a dialog's scrolling body does not cut it.

### Curation (milestone 2)

1. Inventory the kit's icons by family: status, priority, navigation, actions, properties and activity.
2. For each one decide: **keep the concept with our own drawing**, **replace with Lucide or Octicons**, or **drop**. Concepts outside the scope are dropped (for example teams, triage and SLA).
3. Add what the new scope needs: PR, check, workflow, run, job, release, tag, branch, commit, document, notification, snooze and mute.
4. Build an "Icons" page in Figma, everything on the same grid, and export SVGs to `ui/src/icons/`.

#### Approved (2026-12-10)

The owner approved the families below on 2026-12-10; the drawings are in `ui/src/icons/`.

- **Status** (`StatusIcon`): our own. Backlog a dashed ring, todo a ring, in progress a ring with a half-filled disc (the fraction waits for the Project to say how far), done and canceled a filled disc with a check or a cross cut out. Duplicate is drawn when a status maps to it.
- **Priority** (`PriorityIcon`): our own, in two styles the user switches in the split row at the bottom of the list's view menu (kept in `state.db`, key `priority_icons`). **Lines** is the default: no priority a dashed line, low to high one to three lines, urgent three exclamation marks. **Bars**: no priority three short dashes, low to high signal bars lit one to three (an unlit bar in `border/strong`), urgent the three bars turned into exclamation marks.
- **Checks:** Keyline `circle-check`, `circle-x`, `loader-circle`, `ban` (the pull request chip) and `circle-slash` (skipped), `clock` and `circle-dashed`, in the `check/*` tokens. They replace the own drawings proposed below.

#### App shell (2026-12-13)

Since 2026-12-17 (owner) every drawing is Keyline, copied into `ui/src/icons/keyline.ts` with no dependency on the package; the stroke comes out 1.17 px at 14 px. The Issues page icon is one constant in `NavIcons.tsx`.

| Sidebar entry | Source |
|---|---|
| Inbox, Issues, Views, Pull requests | Keyline `inbox`, `circle-progress-half` with a filled center dot (`r` 2, our addition, 2026-12-17, owner), `layers`, `git-pull-request` |
| Pin view, Customize workspace, More | Keyline `pin`, `sliders-horizontal`, `more-horizontal` |
| Releases, Actions, Sources | Keyline `package`, `workflow`, `database-cog` |
| Documents | Keyline `file-text` |
| Appearance, Commands | Keyline `palette`, `command` |
| Sync now, Sign out | Keyline `refresh-cw`, `log-out` |
| Sync info, close | Keyline `info`, `x` |
| Sync of the Projects | Keyline `cloud`, `cloud-off`, `cloud-alert` |
| Not in a project, project and view icons | Keyline `square-dashed`; any Keyline drawing (a new project wears `box`, a new view `layers`) |
| Issue list filter menu | Keyline `list-filter` |
| Issue and pull request states | Keyline `circle-dot` and `circle-check`; `git-pull-request`, `git-pull-request-draft`, `git-merge`, `git-pull-request-closed` |
| Elsewhere | `chevron-right`, `chevron-down`, `plus`, `calendar`, `clock`, `more-horizontal`, `check`, `x`, `git-branch`, `box`, `package`, `list`, `columns-3`, `timeline` and `panel-left` (not in Keyline's set: drawn in its plain stroke, 2026-12-18, for the Timeline and Split views), `arrow-left`, `arrow-right`, `corner-down-left` (key chips for → and Enter), `eye`, `message-square-plus`, `triangle-alert`, `ban` |

Own drawings that stay: `StatusIcon`, `PriorityIcon`, the pard mark, the GitHub mark, the empty-state drawing and the progress rings. The sidebar's Appearance icon and the `palette` project icon are the same drawing; a project that wears it shows it twice.

The sidebar uses `assets/brand/mark.svg` in `accent`. Sign-in keeps the mark's original gold. The wordmark and header sit directly on the night illustration above the river. The GitHub button uses `shadow/dialog` and shows the focus ring on keyboard navigation. The device code and error panels blur only the scene inside their edges. Only this screen uses Pard Dark colors regardless of the workspace theme.

#### Proposal (2026-12-09)

The Source column below is the proposal as it was; since 2026-12-17 (owner) Lucide and Octicons are replaced by Keyline (see the top of this section).

Node ids are the kit's icon components on page `8:2`. Where the icon id is not known yet, the id given is the component that uses the icon, marked "in". The kit's icons stay in place until the proposal is approved. No vector is copied, traced or redrawn from the kit.

Decisions: **Own** = keep the concept, our own drawing. **Lucide** / **Octicons** = replace with that icon. **Drop** = out of scope.

| Family | Kit icon (node) | Decision | Source |
|---|---|---|---|
| Status | `circle` (todo) `19:743` | Own | — |
| Status | `status-1` (in progress) `19:165` | Own, with a fill per fraction | — |
| Status | `check` (done) `22:1823` | Own | — |
| Status | `auto-closed` (canceled) `35:717` | Own | — |
| Status | backlog (dashed circle), in `68:2782` | Own | — |
| Status | `loader` (sub-issue in progress) `22:1386` | Own, merged with in progress | — |
| Status | progress wheel `106:5615` | Own, same drawing as in progress | — |
| Status | duplicate (not in the kit) | Own | — |
| Priority | `warning-square` (urgent) `60:1901` | Own | — |
| Priority | `priority` (signal bars) `19:161`; high, medium and low in `60:1876` | Own | — |
| Priority | no priority, in `60:1876` | Own | — |
| Navigation | `chevron-down` `14:38`, `14:28` | Lucide | `chevron-down` |
| Navigation | `triangle` (disclosure) `28:468` | Octicons | `triangle-down`, `triangle-right` |
| Navigation | `inbox`, in `28:329` | Octicons | `inbox` |
| Navigation | `issues`, `issues-2` `22:1397` | Octicons | `issue-opened` |
| Navigation | `layers` (views), in `28:329` | Lucide | `layers` |
| Navigation | `view-list` `22:1387` | Lucide | `list` |
| Navigation | `board` `22:1393` | Lucide | `kanban` |
| Navigation | `move-menu` (drag) `28:526` | Lucide | `grip-vertical` |
| Navigation | navigate issues arrows, in `88:3122` | Lucide | `arrow-up`, `arrow-down` |
| Navigation | `network` (teams) `20:755` | Drop | — |
| Navigation | workspace and team menus, in `28:732`, `28:775` | Drop | — |
| Navigation | `issues-3` (sidebar banner), in `34:686` | Drop | — |
| Actions | `plus` `19:156` | Lucide | `plus` |
| Actions | `close` `22:1379` | Lucide | `x` |
| Actions | `three-dots` `22:1388` | Lucide | `ellipsis` |
| Actions | `check` (menu selection) `14:69`, `check-2` (checkbox) `78:2994` | Lucide | `check` |
| Actions | `star-outline` `19:282`, star-filled | Lucide | `star` (filled for on) |
| Actions | `attachment` `22:1394` | Lucide | `paperclip` |
| Actions | search, in `34:421` | Lucide | `search` |
| Actions | new issue, in `34:396` | Lucide | `square-pen` |
| Actions | expand, in `66:2680` | Lucide | `maximize-2` |
| Actions | link, in `88:3186` | Lucide | `link` |
| Actions | copy, in `88:3193` | Lucide | `copy` |
| Actions | branch, in `88:3200` | Octicons | `git-branch` |
| Actions | text editor, in `84:3649` | Lucide | `bold`, `italic`, `strikethrough`, `code`, `list-ordered`, `quote`, `link` |
| Properties | `user-circle` (assignee) `19:281` | Octicons | `person` |
| Properties | `label` `19:160` | Lucide | `tag` |
| Properties | label dots `68:3170` | Own (a dot in the label's GitHub color) | — |
| Properties | `calendar-empty` (date) `22:1844` | Lucide | `calendar` |
| Activity | log events, in `109:6354` | Octicons | `comment`, `history`, `issue-closed`, `issue-reopened` |
| Activity | subscriber, in `109:6120` | Octicons | `bell` |

New icons the scope needs:

| Concept | Decision | Source |
|---|---|---|
| PR open / draft / merged / closed | Octicons | `git-pull-request`, `git-pull-request-draft`, `git-merge`, `git-pull-request-closed` |
| Check success / failure / running / skipped / queued | Own | — (as a fallback, Octicons `check-circle-fill`, `x-circle-fill`, `sync`, `skip`, `clock`) |
| Workflow | Octicons | `workflow` |
| Run | Lucide | `circle-play` (Octicons also has `play` at 16 px) |
| Job | Octicons | `checklist` |
| Release | Octicons | `package` (GitHub uses `tag`, which clashes with git tags) |
| Tag | Octicons | `tag` |
| Branch | Octicons | `git-branch` |
| Commit | Octicons | `git-commit` |
| Document | Lucide | `file-text` |
| Notification | Octicons | `bell` |
| Snooze | Lucide | `alarm-clock` |
| Mute | Lucide | `bell-off` |

The ids marked "in" and the kit's full icon list still need one Figma read: list the `COMPONENT`s of 16 px or less on `8:2`.

## Shadows

Elevation tokens. The values are in `ui/src/themes/shadows.json`, one set for dark themes and one for light ones. They are not part of a theme file and not editable: every theme, built in or custom, takes those of its kind. A shadow adds depth; the border separates. The content card takes `shadow/raised`; rows, list groups, the sidebar and confirmations written into the page have none.

Depth (2026-12-18, owner, option "Soft"). A black shadow cannot show on a near-black window, so in dark themes every raised layer (card, buttons, tooltip, menu, dialog) has two parts: a faint light top edge (`inset 0 1px 0`, white at 5 to 22%) and a wide, soft shadow below with a dark 1 px contact ring; a test holds the dark set to that shape. Light themes use a short contact shadow plus a soft ambient one. Layers further up cast longer shadows: control, card, menu, dialog.

| Token | Use |
|---|---|
| `shadow/raised` | Content card, the floating selection pill |
| `shadow/control` | Secondary button |
| `shadow/primary` | Primary button |
| `shadow/tooltip` | Tooltips |
| `shadow/menu` | Menus, popovers, select lists, the note in a menu's place |
| `shadow/dialog` | Command palette, Appearance, new-issue and discard dialogs |
| `shadow/on-image` | Device code and error panels over the same night illustration in both theme families |
| `shadow/vignette` | Inset shadow that darkens the sign-in illustration toward its edges, to keep focus on the center |
| `shadow/ring` | The 1 px gap around overlapping avatars, in the content card's color |

## Component measurements

- **Board.** Status columns have a 40 px heading, a count, and a vertically virtualized stack of 104 px cards with 8 px gaps. Four columns fit at 1200 px. Smaller windows scroll horizontally and the filter bar wraps. Focus uses the accent outline, selection uses a check.
- **Appearance.** Show miniature issue lists in each theme's own colors. Apply previews to the whole window and restore the previous values on cancel. A theme from the generator opens on its controls; the color by color editor, under "Advanced", groups tokens by role and pairs each color picker with a keyboard-editable hex value.

Taken from the reference kit on 2026-12-05. Colors always come from the tokens above.

- **Button** (`16:114`; 2026-12-14): 28 px (`--size-control`), `control` type, 12 px side padding. Primary and secondary are pills, tertiary has the row radius; small ones in toolbars are 24 px (`--size-pill`). Primary hovers in `accent/hover`, the others in `bg/hover`. Focus: the one ring. Disabled: opacity 0.6.
- **Icon button:** 28 × 28 px.
- **Inbox selection** (2026-12-18, owner): a `Select all` checkbox (indeterminate while some rows are checked) sits at the left of the Inbox bar; its tooltip names `Ctrl+A` (`list.selectAll`, as in the issue list and Actions). Checked rows show the count, Done, Mark read and Clear in the bar. Rows carry the same checkbox and `bg/selected` tint as the issue list, with the same model (`ui/src/screens/selection.ts`): `X` toggles, Shift with `J`/`K`/arrows or a Shift+click extends a range from the anchor, `Esc` clears. The hint bar lists `select` and `select all`.
- **Pill** (`.pill` in `ui/src/base.css`): 24 px, fully rounded, 1 px `border/default`, `meta` text in `text/secondary`, no fill. Color only in an icon or in the `.dotted` 8 px dot (branches, release badges, the pull request state). Its words sit in `.pill-text`, trimmed to the capitals so they center with the icon or the dot in any font (2026-12-16, owner).
- **Pull request state** (2026-12-16, owner): one pill on the card, the row and the issue's linked pull requests, whatever the status, saying what the open pull request waits for. Color only in the icon: Draft (`text/muted`), Checks failed, Changes requested and Conflicts (`check/failure`), Checks running (spinner, `check/running`), Needs review, Blocked and Checking (`check/queued`), Ready to merge (`check/success`). With several open, the one that needs attention most, then `+N`; the tooltip lists them all. A click opens the pull request, on its checks when they failed. It never shrinks.
- **Labels on a card** (2026-12-16): a label is whole or absent. One that does not fit between the state and the date leaves the line, and stays in the tooltip and the accessible description.
- **Text field** (`11:130`; 2026-12-14): 32 px (`--size-field`), 28 px in the filter bar, row radius, 1 px `border/default` on `bg/elevated`, `ui` type, 12 px side padding. Focus: the one ring, over the border (the release form's fields show an `accent` border instead). Select (`14:344`): 58 px with label.
- **Select** (`14:344`, 2026-12-13, from the measurements here, without a Figma read): every drop-down is `<Select>` (`ui/src/screens/Select.tsx`), since the OS draws a native `<select>`'s list and ignores the tokens (ESLint `pard/no-native-select`). The trigger is the filter bar's menu (32 px, `bg/elevated`, 1 px `border/strong`, row radius, `ui-strong` type, a 4 px chevron in `text/secondary`, an `accent` border while open, the app's one ring on focus) unless a screen gives it its own class. The list is a `.surface` with 4 px padding, at least as wide as the trigger, at most 8 options before it scrolls, 4 px under the trigger or above it when there is no room below. Options are 32 px with the row radius, `bg/hover` on the active one and the 16 px check on the chosen one; a group has a `meta` heading in `text/secondary`. `Enter`, `Space`, `↑` or `↓` open it, `↑`/`↓` move and wrap, `Enter` or `Space` pick, `Esc` closes unchanged, `Tab` or a press outside closes. The focus stays on the trigger, and no letter shortcut acts while it does.
- **Menu option** (`14:100`): 32 px tall; 8 px vertical and 6 px left padding; row radius; 16 px check on the right when selected.
- **Menu with search** (`40:1597`): 210 px wide; 36 px search; 32 px options.
- **Command palette** (`19:739`, updated 2026-12-14): the `.surface .palette` recipe (640 px wide, 12 px corners, `shadow/dialog`); 40 px search and 46 px options (`--size-palette-input`, `--size-palette-option`); the highlighted option is `bg/hover-menu`.
- **Key** (`19:534`; 2026-12-14): a chip in the UI font, `meta` type, 1 px `border/strong` outline, key radius, 17 px tall and at least as wide; `ui/src/shortcuts/Keys.css` is its one definition. Its text is `text/muted` everywhere (2026-12-14, owner), quieter than the label beside it, so the label reads first and the key second: no place restyles a chip's color. A footer's line of hints with chips (the hint bar, the palette and Appearance footers) words them in `text/muted` too, as quiet as the chips, so the footer stays in the background (2026-12-18, owner). It reads at 4.5:1 on every surface a chip sits on, `bg/elevated` included (tests over the built-in and generated themes). In the UI a key is a `<kbd>` with a chip class (`key`, or a screen's own `*-key` such as `palette-key`); ESLint `pard/key-chip` flags a `<kbd>` without one and the `key` class on any other element (2026-12-12).
- **Shortcuts** (2026-12-13): every shortcut is declared in `ui/src/shortcuts/registry.ts` and the rest of the UI names it by id: `pressed(e, id)` to act, `chips(id)`, `keyText(id)` and `ariaKeys(id)` to show it. Only that folder reads a key from an event or draws a `<kbd>`; ESLint `pard/shortcuts-module` flags it anywhere else, as well as key names compared by hand, hand-written chip lists and `aria-keyshortcuts`, and sentences that spell a key.
- **Hint bar** (2026-12-13): the screen's keys sit in a 28 px bar below the content card, on `bg/app` (no fill or line of its own, `meta` type in `text/muted`, as quiet as its chips, 16 px between hints, 32 px side padding, 16 px up to 960 px), each hint its chips then its words. No bar when there is nothing to say (inside the app shell its row stays, so the card does not move). What holds the focus (a comment or review box) wins over what is open (a detail), which wins over the page. No hint line sits inside a screen; a dialog with its own footer (Appearance, the command palette) keeps its hints there.
- **Tooltip** (`22:2058`; 2026-12-14): at least 27 px tall, a `.surface` with the row radius and `shadow/tooltip`, 8 px side padding, `meta` type; 3 px between keys.
  - Buttons show their shortcut only in the tooltip; hints use `<Tooltip>`, never `title` (2026-12-13).
- **Sidebar item** (`28:329`; 2026-12-14): 28 px (`--size-sidebar-item`), row radius, 8 px side padding, 14 px icon in a 16 px slot (1 px margins) with an 8 px gap (2026-12-17, owner), `ui-strong` type in `text/nav` (2026-12-17, owner; the heading, the counts, "Soon", the quiet "New project" line and the footer icon buttons too, icons follow the item); hover and the current page are one look (2026-12-17, owner): `text/primary` on `bg/active`, the count in `text/muted`, written once in `AppShell.css` for every item and icon button of the sidebar (a disabled or "soon" item never lights up; a failed sync button keeps `danger`). The paint eases in over `--duration-nav-in` (140 ms) and out over `--duration-nav-out` (240 ms), see Motion. 220 px sidebar.
- **App shell** (2026-12-14, owner): the window and the sidebar are on `bg/app`, with no line between them. Beside the sidebar, top to bottom: a title row on `bg/app`, as tall as the brand row (`--size-row`) so the two line up, with the page's name as the `h1` in the `section` style and room on its right for page actions (32 px side padding, 16 px up to 960 px); the page's card on `bg/panel`; and a footer row holding the hint bar. Inbox, Pull requests, Releases and Sources carry no title of their own inside the card, and the Releases list and its empty state sit on the card with no box of their own and the release detail sits on the card too, like the pull request's: no border or background of its own, only a 1 px `border/subtle` between list and detail, while blocks inside it such as the base/target compare bar keep their surface (2026-12-14, owner), an opened Actions run sits on the card with no box of its own: a 1 px `border/subtle` divides jobs from steps, and only a log tail keeps its code panel (2026-12-14, owner). The card is inset 12 px (`--layout-panel-inset`) from the right, has the surface radius, a 1 px `border/subtle` and `shadow/raised`, and it scrolls on its own (24 × 32 px padding, 16 px in windows up to 960 px). Sign-in, the starting screen and the first Sources setup have the whole window. Top to bottom in the sidebar (updated 2026-12-19, owner): a 44 px brand row with a `pard` menu trigger (Sync now, Sources, Appearance, Sign out) and quick `Commands` and `New issue` icon buttons; `Inbox` pinned at the top with its unread count; a collapsible `Workspace` section (`Views`, customizable modules defaulting to `All issues` and `Pull requests`, plus a collapsible `More` drawer holding `Actions`, `Releases` and `Documents` with a Customize popover); the `Projects` section with expandable project groups (each showing `Issues` and its pinned saved views indented under a `border/subtle` guide line, plus `Not in a project`); and a minimal footer holding only the failed-read card (when present) and the sync status / initial-read icon buttons (`Sync status` opens to the right).
- **Shortcuts in tooltips** (2026-12-13): a button never holds its key; its tooltip does, 500 ms after hover or at once on keyboard focus, gone on blur, mouse leave or `Esc`, to the right of a sidebar item and above a footer icon, inside the window. Lines: the label in `meta` type, then the key chips.
- **Sync info and first read** (2026-12-13): the `i` at the foot of the sidebar (in `danger` while a read failed or the local copy cannot be read) opens a popover above it, a `.surface` with 8 × 10 px padding and at most 280 px, saying what is synced, loaded and last read. While the first read runs, a 16 px ring in `accent` beside it fills with the mean of the known shares (spinning when none is known, still under reduced motion); its popover (at most 360 px) lists each scope over the page, and a click pins it until `Esc` or a click outside.
- **Narrow windows** (2026-12-17, owner's report): from the 720 px minimum up, a detail has one vertical scroll container and no horizontal one in the card, and its body column takes the room its pane gives it up to the 760 px measure. Up to 960 px a detail that sat beside another pane stacks instead: the issue's properties become a wrapping row of pills under its state line (which ends with the update date), its pull requests and links go under the description, an Actions run's jobs over its steps (the whole page scrolls), the Releases list over the release (the list keeps a short scroll of its own); the pull request shows the list or the open pull request, one at a time (below 760 px of card); the list alone takes the whole width while no pull request is open. A long title or branch name is cut with an ellipsis on one line, its full text in a tooltip; header actions wrap. `ui/e2e/narrow-window.spec.ts` measures it.
- **Footer card** (2026-12-13): `bg/elevated`, 1 px `border/subtle`, card radius, 10 px padding, `meta` type, a 16 px close at the top right. It holds the failed reads ("N reads failed" and the first one), which come back when a new failure arrives.
- **List row** (`62:2104`; updated 2026-12-13): 44 px tall, 11 px vertical and 12 px left padding. Checkbox, 16 px priority, issue number as an id (UI font, `text/muted`), 16 px status icon on every row (priority and status are bare buttons that open their menu on click, `bg/active` and `--radius-key` under the pointer; a row changed in pard holds its place until the list settles, see the PRD; 2026-12-19, owner), title, then right-aligned metadata: labels (up to 3 + `+N`), the pull request state, or for a merged or closed pull request its badge (PR icon and `#N`, or `N PRs` when several: `pr/merged` purple merged, `danger` closed), and the pard Project that holds the issue (its icon and name, `N Projects` when several; left out while one Project is open, since every row is in it; 2026-12-18, owner), stacked tightly when 2 or more pills exist (every pill keeps its natural width, up to `200 px`; each later one lies over the one before so that `50 px` of a label (its dot and about three letters, as Linear; 2026-12-19, owner), or the PR badge and `+N` whole minus the `12 px` overlap, stay visible, the last pill whole; a stacked pill is clipped to that slice and the overlap, so a label wider than the pill over it never shows past that pill's end; opaque row-colored background, `shadow/control` so each pill is a small raised layer; a label's name (and `+N`) in `text/muted` at 70% opacity, between `text/muted` and `text/faint`, quieter than the PR and the Project in `text/secondary`, its dot whole and carrying it, and `text/primary` at full opacity under the pointer (2026-12-19, owner); the row reserves exactly the stacked width, measured, so the stack never reaches the date) and spreading over the title on hover or focus (`+4 px` gap, a soft `16 px` left edge) as a cascade from the left (2026-12-18, owner): see "Row pills spreading" in Motion; it moves by `transform` and `clip-path` alone and never reflows the title; every pill has a `<Tooltip>`: the label's name, the pull requests' number, title and state, the Projects' names; followed by write mark, up to 3 round avatars (`--size-avatar`) overlapping with a 1 px ring (`shadow/ring`), and the short date at the far right. Group header (`60:1809`): 36 px, collapsible with a disclosure chevron on the left and a `+` new-issue icon button on the right. Softer than the kit (owner, 2026-12-10): no divider between rows; the group header and the hovered or focused row have the row radius, the row's background 2 px in from top and bottom; no accent bar on the focused row. Hover is neutral (`bg/hover`); the focused row and the checked ones are tinted (`bg/selected-rest`, lit to `bg/selected` under the pointer: see "Selection glow" in Motion), with no border, and while rows are checked an `accent` ring marks the focused one (2026-12-14). Board cards: `bg/elevated`, `border/subtle`, card radius, on columns with no border of their own and a 36 px tinted header.
- **Actions toolbar and bulk selection** (2026-12-18, owner): at 950 px the toolbar stays on one line: the count, the repository, `Run workflow`, and on the right a secondary `Filter` button that shows the number of filters on (in `accent`, `num` type). It opens a 260 px `.surface` popover from the button's right edge with the five filters as `<Select>`s, each under a `meta` label in `text/muted`, and `Clear filters`; the focus goes to the first one, `Tab` walks them, `Esc` closes it and gives the focus back to the button, a press outside or tabbing out closes it. A run row has the issue list's checkbox (shown on the pointed, active and checked rows, and on every row while any is checked); checked rows rest in `bg/selected-rest` and, while any is checked, an `accent` ring marks the active one. The floating pill is the issue list's (`<BulkPill>`) with the count, `Select all` (`Ctrl+A`, gone when all are checked), `Re-run failed jobs` (`R`), `Cancel run` (`C`) and `Clear`; its buttons are disabled while a bulk command is in flight. A `meta` line in `text/secondary` under the toolbar says, once every write has answered, what the last bulk command did: how many runs went through, how many failed with the first reason, and how many it skipped ("Cancelled 4 of 5 runs. 1 failed: The run already finished."). The runs that failed stay checked. The `Filter` popover opens under its button, above it when the window has no room below (`placeBox`), and shares its closing (press outside, `Esc`) with the Display menu. A run subtitle cut by the row shows its full text on a tooltip, as the title and branch do. The Releases page, like every page with keys, sets its hint bar: the list's keys, or the composer's while it is open.
- **Bulk selection** (2026-12-14, owner; one rule for every list, 2026-12-18): the issue list, the board and the Actions run list share one model (`ui/src/screens/use-selection.ts` over the pure `selection.ts`: `X`, Shift ranges, `Ctrl+A` as the one `list.selectAll`, `Esc`) and one floating pill (`<BulkPill>`, `ui/src/screens/BulkPill.tsx`: the count, the screen's own buttons, then `Clear`); what a filter, a fold or a sync hides is unchecked, and the buttons wait while a bulk command is in flight. The one exception is the Inbox, which keeps its header toolbar (the `Select all` checkbox, the count, Done, Mark read and Clear sit in the bar) because its rows have no list floor to float over. No toolbar elsewhere. While an issue is checked, a 32 px pill (`bg/elevated`, `border/subtle`, `--radius-full`, `shadow/raised`) floats over the list or board, centered, 16 px above the bottom, with the surface's enter and exit motion (none under reduced motion): the count ("2 selected"), `Commands` (opens the command palette) and `Clear`. Status, priority, labels, assignees and close/reopen have no button: they keep their shortcuts. The count has no tooltip (2026-12-14, owner): resting the pointer on a checked row or card opens a small menu of those five (2026-12-14, owner): a `.surface` in `bg/menu`, built as the context menu (190 px, 32 px items, key chips on the right, a chevron on Status, Priority, Labels and Assignees), 12 px right and 16 px below the pointer (on the other side of it near a window edge), only after the pointer rests still (4 px of drift) for `--delay-tooltip-rest` (1 s), never at once after a neighbouring tooltip and never on keyboard focus. It stays while the pointer is on the way to it (the area between the resting spot and the menu), on it or on a line's menu; moving elsewhere or scrolling takes it away. Hovering or clicking one of the four, or pressing its key while the menu is open, opens that field's menu (the ones `S`, `P`, `L` and `A` open, with their search and keys) beside the line, placed as a context menu's submenu, its first option level with the line; a pointer heading to it may cross other lines, and one that stops on a line gets it after `--delay-submenu-aim`. Picking applies to every checked issue and closes both. Close or Reopen acts at once, by click or `Shift+C`. `Esc` leaves the field's menu, then this one, and only a further `Esc` clears the selection. A key it has no use for (a modifier alone aside), a press, a click, the context menu or a drag keeps it away until the pointer leaves the row. A part with a hint of its own (priority, number, pills, a cut title) shows that one instead, and unchecked rows and cards have none. With the menu closed the five keys act as ever. Nothing moves when it appears; 56 px of room under the last row or card lets it scroll out from under the pill, and the focused one is kept above it.
- **Issue detail side:** no panel of its own (owner, 2026-12-10). The fields sit on the page background in sections with a heading in `text/muted`, as are the field names (Properties, Sub-issues, Blocked by), 32 px apart, with no divider. Properties always shows Status, Priority, Estimate and Milestone (`None` in `text/secondary` when empty), each a quiet button that opens its menu. A milestone has its date beside it in `meta`, in `danger` with the word `overdue` once past. An owner with no Priority field gets one line under Priority with a link to the GitHub page that turns it on; Assignees come with 18 px avatars and logins (`Unassigned` when empty). Each label has an 8 px dot in its GitHub color, taken only if it is 6 hex digits, else `text/muted` (2026-12-10).
- **Description HTML** (2026-12-10): `<details>` has a 1 px `border/subtle` outline, the code radius, 8 × 12 px padding and a `bg/elevated` background; `<summary>` is weight 500 in `text/secondary`, `text/primary` when hovered or open. `<kbd>` is in the UI font at 0.85em, with a 1 px `border/strong` outline and the key radius.
- **Projects and views in the sidebar** (updated 2026-12-19): a "Projects" heading in the `meta` style with cloud sync and a 20 px "+", then one expandable group per project in the user's order (its icon, its name cut with an ellipsis and whole in the tooltip, and a 12 px disclosure chevron). Expanding a project reveals `Issues` and any saved views pinned to that project (no separate Favorites section). Global pinned views sit indented under `Views` in `Workspace`. Below the projects sits "Not in a project" with a dashed square in `text/faint` and the count of open issues, only while some project exists and some open issue is in none. With no project, one quiet `New project` line. The section scrolls on its own, so the minimal sync footer never moves. Right click, `Shift+F10` or the menu key on a project opens New view, Edit, Move up, Move down and Delete; on a pinned view it opens Edit view, Unpin from sidebar and Delete view. Dragging a project shows a 2 px `accent` insertion line; only a drop in the list saves. While an editor or delete question is open, the sidebar is disabled.
- **Project editor** (2026-12-17): a dialog. A 28 px icon button (the icon picker, with its color swatches) beside the name, which until typed follows the checked repositories (`pard - haven`) and is selected whole on focus or click; "What goes in", one line per chosen repository with a checkbox and, once checked, a `<Select>` of `All issues` or `Only some labels`, which adds the labels as pills with a 16 px remove icon and `Add label`. A search over 8 repositories. At the foot, the live count of issues, Cancel and Save. A refusal shows under what it is about; leaving with changes asks first.
- **Project sync** (2026-12-17): a 20 px cloud button in the "Projects" heading, left of the "+", while a project exists or the sync is on: `cloud-off`, `cloud`, or `cloud-alert` in `danger`; its tooltip says the state. It opens a 480 px dialog on the same frame as the editor (`<DialogShell>`). Off: two radio choices (14 px, `text/muted` ring, filled `accent` with a dot when picked), a new `<login>/pard-data` or one of the account's private repositories. On: the repository as a link, when it was last checked, or the reason it stopped in `danger` with `Try again`; `Turn off` and `Close`.
- **Copy from a GitHub Project** (2026-12-17): opened from the palette or the foot of Sources. The same 480 px dialog, one step at a time: the permission, the Project, the preview, done. The preview has one checkbox line per kind with the count on the right, and `from “Stage”` when the Project calls it something else; a kind with nothing to copy is dim and unchecked. A status with no match gets a `<Select>` that starts on `Leave out` and never offers one that closes the issue. What stays out is a closed list with its total, at most 8 lines. While a changed choice is being read, the old numbers stay at 55% and the button waits.
- **Sources** (2026-12-17): "Choose the repositories pard syncs.", a search, and one card per owner (the signed-in account first), at most 960 px wide (centered on the first run). Each owner is an `ui-strong` heading 8 px above its card (`bg/elevated`, 1 px `border/subtle`, card radius) and 24 px to the next; rows are 44 px (`--size-row`), 12 px side padding: checkbox, name in `ui-strong`, notes in `meta` `text/secondary` (private, archived, not available, and "In Backend, Web" for the projects that hold it). The list holds the focus without a ring: the current row is on `bg/selected`. `Enter` saves. An empty list reads `No repositories to show.`, or `No repository matches.` while searching. The footer sits under a 1 px `border/subtle` line.
- **Empty state** (2026-12-14): a drawing of stacked issue rows in the theme's tokens, a title in the `section` style in `text/secondary`, a line in `ui-multiline` in `text/muted` and, when there is one, the action or the progress below, all centered both ways in a 440 px column in the section its content will fill: the area below that section's toolbar. A screen with two panes says it in the content pane (Pull requests: loading, no pull requests and no matches show in the right pane, and the list stays empty; the narrowest window, with one pane, shows them in the list) (2026-12-14, owner). The first read is shown there while no issue is loaded. Every empty, loading or waiting screen uses `<EmptyState>`, centered in the area its content will fill (a positioned box such as `.options-area`); ESLint `pard/empty-state` flags such text written straight into a block element (2026-12-10).
- **Planning menus** (2026-12-17): status, priority, estimate and milestone share one menu (search, options, a check on the value every issue shares). An option some repository of the selection lacks is dim, cannot be picked, and while focused a line under the list says which repository lacks it.
- **New issue** (2026-12-17): under the description, one chip menu for each thing the repository offers (status, starting on Backlog, priority, estimate, milestone), then the labels as outlined pills with a `×`, and `Add label`. Inside a project its label starts picked, and a line warns when the labels picked keep the issue out of it.
- **Filter bar** (2026-12-10): the label, priority and milestone menus look like the Display button beside them (28 px in the filter bar, a pill, `control` weight, `bg/hover` on hover), with a 4 px chevron in `text/secondary` instead of the system arrow.
- **View switch** (2026-12-18, owner; a menu since 2026-12-20, owner): one component, `ViewSwitcher` (`ui/src/screens/ViewSwitcher.tsx`), draws the view switch on All issues and on every pard project's page: the last button at the right of the filter bar, which wears the view on screen (its icon only, the size, border and hover of the filter button; accessible name "View: Board") and opens a menu (`role="menu"` named "View") of the four, the chosen one checked. Under a line, a `Priority icons` row split in two halves, Lines and Bars, holds what the Display button held (folded in on 2026-12-20, owner). `↓`, `Enter` or `Space` open it; `↑`/`↓` move by row (the split row is one stop, on the style that is on), `←`/`→` between its halves, `Enter` or `Space` pick, `Esc` closes. The views are the `VIEWS` list in that file (an id, a label, an icon): a new view is one entry there plus the screen part that draws it. The filter bar is one line while it fits: the title field and the chips of the filters on, then on the right the count, Update view and Reset when they apply, the `Create view` pill (the only pill at rest), the filter button and the view button. The chips wrap among themselves; the right group never splits, and narrower it drops to its own line. The Pull requests bar has the same order: field, author switch, chips, filter button at the right. `ui/e2e/narrow-layouts.spec.ts` measures it at 950x1042. Four views since 2026-12-18 (owner): List, Board, Timeline (Keyline-style `timeline`, three bars) and Split (`panel-left`). The button's tooltip names each view's `G` key (`G L`, `G B`, `G T`, `G D`); each option describes what the view shows. The view is kept in `App` (not saved between runs) and a `G` jump to a view shows it in the open scope. In a saved view the view on screen is part of it: switching offers Update view, which saves the new layout.
- **Timeline** (2026-12-18, owner; `ui/src/screens/IssueTimeline.tsx`, math in `timeline.ts`): the list's rows on a horizontal axis, in the same scroller. An issue has no dates of its own on GitHub (ADR-0012: a cycle is a milestone), so the one date it sits on is **its milestone's due date**: a 12 px point in `accent` (`danger` when the issue is open and the date has passed, `text/muted` when it is closed) with the date in `meta` beside it, on its right, or on its left when the date has passed (an overdue date is before today, so its words never cross the today line). A point is enough (owner, 2026-12-18): there is no bar, and pard keeps no start date of its own. Rows are grouped as the list, with the issues that have a date; every issue with no date, or in a milestone with none, is in a last group, `No dates`. The 64 px header is sticky: months (24 px), the Monday of each week (20 px, week zoom only) and one flag per milestone of the issues shown (20 px, a diamond and its title, cut at the next flag); a dashed line runs from each flag through the rows, and today is an `accent` line with a `Today` pill. The title column (280 px, `bg/app`, `border/subtle` on its right) stays in view while the axis scrolls sideways, and the header stays at the top. Zoom is Weeks (24 px a day) or Months (6 px a day), and `Today` scrolls today to the middle; it opens on today. The axis runs from two weeks (a month and a half at the month zoom) before the first date or today to the same after the last, reaching at most a year back and two years ahead of today (owner, 2026-12-18): an issue dated further out sits pinned at the axis's edge, still worded with its own date, and its milestone has no flag. The keys are the list's: `J`/`K` and the arrows move, `Enter` opens, `Esc` comes back to the same row, `X` and `Shift+J`/`K` select. Read-only: a date changes with the issue's milestone (`M`).
- **Split** (2026-12-18, owner; `Main.tsx`, `IssueList.css`): from a 960 px workspace, the filter bar runs across the whole width, and under it the list is a column on the left that grows with the window (34% of the workspace, from 320 to 480 px; 2026-12-19, owner) and the issue under the keys fills the right, as on the Pull requests page (the same 24 px gap and the same `IssueDetail` component, in its `embedded` form: no Back, and it takes neither the focus nor the keys). `J`/`K` move the list and the right pane follows at once, from memory (no request: the detail is already in the store). `Enter` gives the keys to the detail (the list stays in view, `J`/`K` still walk the list's order, `Esc` gives the keys back); a click on a row focuses it. With no issue to show it says "No issue selected". Below 960 px (an issue has a side column, so it needs more than the Pull requests page's 760 px) Split is the list alone, `Enter` opens the issue alone and `Esc` brings the list back, as the List does; widening the window brings the second pane in, on the same issue. `ui/e2e/split.spec.ts` measures both at 1500x900 and 950x1042.
- **Search fields** (2026-12-10): the placeholder holds only words and the `/` key is in the hint bar (2026-12-13). No placeholder names a shortcut. ESLint `pard/placeholder-keys` flags key combinations (`Ctrl+`, `+Enter`, `⌘`) and "Press X" in a placeholder, interpolated modifiers included (2026-12-12).
- **List number column** (2026-12-10): as wide as the longest short key (`repo#123`) among all issues, in `ch` of its font, so titles start on one line and filtering never moves them. Group headers are hidden from screen readers; each option says its group and its place (`aria-description`, `aria-posinset`, `aria-setsize`).
- **Issue detail column** (2026-12-10): the breadcrumbs, title, state and description share the description's 760 px measure, The key is shown once, in the breadcrumbs. A field name sits on its value's 18 px line, and a link row's hover padding hangs outside its heading's edge.
- **Comments** (issue detail, 2026-12-11): below the description, 40 px under it and on its 760 px measure, a `Comments` heading (`section` type, `text/primary`) with the count in `text/secondary`, 12 px above the list. Each comment is a card 12 px from the next: 1 px `border/subtle` outline, card radius, 12 × 16 px padding on `bg/elevated`. Its head is one 18 px line, 8 px apart: an 18 px avatar (the kit's comment subsection, `113:6259`, uses 24 px beside the input; the detail keeps the side panel's 18 px), the login at weight 500 and the short date (`Dec 9, 2026`) in `text/secondary`, the full time in its tooltip. The body goes through `<RichText>` (`ui/src/screens/RichText.tsx`), the one pipeline of every GitHub body (descriptions, comments, review bodies, release notes; ESLint `pard/rich-text`), in the `body` style, 6 px below the head and 26 px in, so it starts under the login. Oldest first. An issue without comments shows no heading and no list, only the comment box.
- **Comment box** (issue detail, milestone 3, from the kit's comment subsection `113:6259`): 24 px under the last comment, a 24 px avatar of the viewer, then 24 px to a box on `bg/elevated` (1 px `border/default`, `accent` while focused, card radius) holding a plain-text area (placeholder "Leave a comment..." in `text/faint`, `body` type, 12 × 16 px padding, at least 96 px tall) and a foot row with a secondary `Comment` button on the right; while the box has the focus, the hint bar shows its keys (`Ctrl` `Enter` comment, `Esc` leave; `⌘` on macOS). The kit's attachment icon is left out until attachments exist. A refusal shows one `meta` line in `danger` under the box: "GitHub refused the comment: <reason>". `R` focuses the box from the detail; the hint bar lists it.
- **Own comments** (milestone 3): `Edit` and `Delete` as quiet `meta` text buttons at the end of the comment's head, `text/secondary`, `bg/hover` on hover. Edit swaps the body for the same box as above (with `Save` and `Cancel`). Delete shows one line under the body, "Delete this comment? GitHub keeps no copy.", with `Cancel` and a secondary `Delete` button in `danger` text, focused. A comment's write state is the 6 px mark after its date (as in Write state below), and past "Saving to GitHub…" a `meta` line under its body: "Sent; GitHub has not answered, checking whether it got it…", "Not saved yet, trying again: <error>", or "GitHub refused the change: <reason>" in `danger`.
- **Field menu** (status and priority, `75:2342` and `77:2802`; 2026-12-11, from the measurements above, without a Figma read): the menu with search, a `.surface` 210 px wide. The search is 36 px, borderless, with a 1 px `border/default` line under it and a placeholder ("Change status…"). Options are 32 px with their 16 px status or priority icon, the Project's names and order, and the 16 px check on the current one; at most 8 show before the list scrolls. Status ends with "No status", priority starts with "No priority". It opens 4 px under the focused row or the detail's field, left-aligned with it, and above it when there is no room below. With nothing matching, one line in `text/secondary`. The highlighted option is `bg/hover-menu`.
- **Context menu** (2026-12-14, without a Figma read): a right click, `Shift+F10` or the menu key on an issue row, board card or pull request row (`ui/src/screens/ContextMenu.tsx`, generic: its entries come from `context-menu.ts`). A `.surface` 190 px wide (`--size-context-menu`), opening right and down from the pointer (from under the row by keyboard), to the other side near an edge (a keyboard menu then opens above its row, never over it), and growing from the corner it opens. 32 px items with a row-radius highlight inset 6 px in `bg/hover-menu`, key chips for the shortcuts, a `border/subtle` separator and a chevron for a submenu, which opens without motion. The arrows, `Home` and `End` move, `→`/`←` go into and out of a submenu, `Enter` or `Space` choose, a shown shortcut chooses its item, `Esc` leaves the submenu and then the menu, `Tab` or a press outside closes; the focus goes back to the row. An issue offers Status and Priority (the options of `S` and `P`, the same write), Open on GitHub, Copy link and Copy number; on a selected row it acts on the selection. Past 10 issues, "Open N on GitHub" is disabled and says "Up to 10 at a time" on a second line in `meta` `text/muted`, since each one is a browser tab. A pull request offers Request reviewer (open ones only: it opens the pull request on its Add reviewer popover), a separator, Open on GitHub, Copy link and Copy branch name.
- **Field note** (2026-12-11): where the field menu would open, when it cannot (the issue is in no chosen Project, the Project has no such field, the change was refused): one `meta` line, up to 280 px wide, in `text/secondary`, a `.surface` with 8 × 10 px padding. Any key, a click or 4 s close it.
- **Write state** (2026-12-11): a change made in pard that GitHub has not confirmed shows as a 6 px ring (1.5 px, `text/secondary`); a refused one as a 6 px dot in `danger`, its value back to GitHub's. On the list row the mark sits before the date, with the text in its tooltip and in the row's description. In the detail, one `meta` line under Priority, the text starting on the values' column with the mark hanging 12 px to its left at the first line's middle: "Saving to GitHub…" in `text/secondary`, "GitHub refused the change: <reason>" in `danger`.
- **Detail status and priority** (2026-12-11): each value is a quiet button that opens its menu: `bg/hover` when hovered, hanging 6 px outside the value, with the app's one focus ring.
- **Editing in place** (2026-12-21, `E`, issues and pull requests): the title and description are edited where they are read, in the same type, with no box; `E` leaves the caret at the end of the title and only the title's text takes a click. Nothing on the page moves when the editor opens: a compact bar (`bg/panel`, 1 px `border/default`, `shadow/raised`, surface radius) floats at the top right of the text column, on the breadcrumbs' line, and stays there at any scroll (on a pull request, on the line of its breadcrumbs). It says `Editing` or `Unsaved changes`, then `Cancel` and `Save` (both tertiary), `Esc` and `Ctrl` `Enter` in their tooltips. Leaving with typed text puts the question in the same surface, wrapping its buttons to a second line when narrow: "Discard your changes?", `Keep editing`, `Discard` (focused) and `Save` (primary). With nothing changed the editor closes when the focus leaves it.
- **Release drafts** (2026-12-17, owner): a draft only pard has is the first row of Releases, with a "Not sent to GitHub" pill (dot in `text/muted`); a click opens it in the composer, and its row stays lit while it is edited. A draft on GitHub with text not sent says "Unsent changes" in its row. In the composer, "Saved in pard, not on GitHub" sits by the buttons and the primary one is "Send draft to remote". Discard asks in the small `alertdialog`, focus on Cancel.
- **Close and reopen** (2026-12-11): a 24 px tertiary button after the state badge, "Close issue" or "Reopen issue" (`Shift` `C` in its tooltip); the issue's own write note (title, body, state) follows on that line, in the write state's style.
- **New issue** (2026-12-11, Figma `96:4315`, one screenshot): a dialog 750 px wide, 13% of the window from the top, over the list or the detail, which stay visible: `bg/menu`, 1 px `border/strong`, surface radius, 12 × 16 px padding. The head is one `meta` line: the repository as a 24 px chip menu, `›`, "New issue". Then the title (`section` type, borderless, placeholder "Issue title"), the description (`ui-multiline` type, borderless, at least 110 px, "Add description…"), the status and priority as 24 px chip menus (pills with a 1 px `border/strong`, `bg/hover` when hovered), and a footer 12 px under a 1 px `border/default` line: where the issue goes ("Goes into <Project>." or "<repo> is in no chosen Project: the issue is created without one."), `Cancel` and `Create issue` (`Esc` and `Ctrl` `Enter` in their tooltips). The kit's assignee, label and attachment chips and "Create more" are not built yet. Since 2026-12-14 it takes the shared dialog recipe: `overlay` behind it and the dialog motion, as does the question before discarding a refused issue.
- **New issue in the list** (2026-12-11): until GitHub answers, its number reads `name#new` and it carries the pending ring; it is focused when created from the list.
- **Checkbox** (`62:1963`): 14 × 14 px, key radius. **Toggle** (`22:1232`): 30 × 20 px. **Filter button:** 24 px.
- **Scrollbars** (2026-12-13, owner's request, without a Figma read): 14 px wide or tall, track and corner transparent. The thumb is 8 px drawn inside the 14 px hit area, fully rounded, at least 32 px long, `border/strong`, `text/muted` when hovered or dragged. One arrow button at each end, 14 × 14 px with no background: an 8 × 4 px triangle in `text/secondary`, `text/primary` when hovered. They are `::-webkit-scrollbar` rules in `ui/src/base.css`, the only place scrollbars are styled (ESLint `pard/scrollbar-styles`); an engine without them gets `scrollbar-color` in `border/strong` on a transparent track. On macOS this replaces the overlay scrollbar with one that takes room.

## What to change in Figma

The file is still a copy of the reference kit. To turn it into the app's design system:

1. **Colors.** The kit's colors are 71 **paint styles** (not variables) named after their own hex value or role (`grey/858699`, `primary/5E6AD2`, `ui/*`, `decoration/*`). Create the semantic collection from the table above, with one mode per built-in theme (Ayu and Gruvbox), and rebind the components to it. Then delete the old styles.
2. **Typography.** Today there are 18 text styles in Inter, the app's UI font. Replace them with the styles in "Typography", add Geist Mono for code and git, and revisit the 100% line heights.
3. **Icons.** The status, priority and navigation icons are the kit's. Follow the curation in "Icons".
4. **Radii and spacing.** Today they are loose values. Create number variables (the radius scale in "Shape"; spacing 4, 6, 8, 12, 16) and bind the components.
5. **Shadows.** Bind the components to the four elevations in "Shadows", without the glow on the destructive button.
6. **Sample text.** Replace "My Workspace" and the `MY-4` numbers with the app's format (`repository#123`).
7. **Pages.** Delete "Thumbnail" and "To Do", or reuse one as "Themes" (one screen in each mode).

### Conversion status (2026-12-09)

- **Done:** the collection "Theme" (`VariableCollectionId:2206:2126`, 27 color variables, scopes and WEB code syntax) and the collection "Layout" (`2206:2154`: `radius/3`, `radius/4`, `radius/6`, `space/4` to `space/16`).
- **Done:** on page `8:2`, 1,136 style references on 951 nodes outside instances rebound to the semantic tokens. Label dots, the workspace avatar and the team icon were detached to plain colors, because their color is data, not theme.
- **Blocked: modes.** The file's Figma plan (Starter) allows one mode per collection, so "Theme" holds only Ayu Dark. Each variable's description lists the other four themes' values. Adding the modes needs a plan that allows at least 5.
- **Blocked: the Figma MCP call limit** of the Starter plan was reached. Still to do:
  - Rebind the 616 instance overrides on `8:2` (mostly icon colors), the swatches in `11:23` and the overrides on `84:3815`.
  - Delete the 71 paint styles.
  - Typography (Inter and Geist Mono are available in Figma), Layout bindings, shadows, sample text and pages.
- **Mapping used** (by meaning, so a later run can finish it):
  - Text: `grey/EEEFFC`, `grey/E0E1EC` and `grey/D2D3E0` → `text/primary`. `grey/858699` and `ui/icon-default` → `text/secondary`. `grey/4C4F6B` and `ui/icon-default-2` → `text/muted`.
  - Backgrounds: `ui/app-background` → `bg/app`. `grey/191A23`, `grey/151621` and `ui/background-sub-issue` → `bg/panel`. `grey/1D1E2B`, `grey/292A35`, `ui/tooltip-background`, `ui/background-command-bar` and `ui/linear-gradient` → `bg/elevated`. Hover fills → `bg/hover`. `primary/2A2B51`, `primary/222342`, `primary/242546` and `ui/button-issues-hover` → `bg/selected`.
  - Borders: `ui/divider`, `ui/border-command-bar` and `grey/2C2D3C` → `border/default`. Field and hover outlines → `border/strong`.
  - Accent and states: `primary/*` → `accent`, except `5E6AD2` → `status/done`. White text on primary buttons → `accent/text`. `decoration/red` (outside label dots) → `danger`. `decoration/orange` → `priority/urgent`. `decoration/yellow` → `status/in-progress`, or `accent` on stars. `decoration/grey` → `status/canceled`. `decoration/green` → `check/success`.
