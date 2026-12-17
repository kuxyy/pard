# ADR-0009: Our own visual identity, with generated themes, design tokens and user-chosen fonts

- **Date:** 2026-12-09
- **Status:** Accepted

## Context

The app uses as a quality reference the components of a Figma Community kit that reproduces a well-known issue tracker. Copying the kit's colors, icons and typography would make the app look like a clone and create brand risk, all the more as open source. The owner wants Ayu Dark and Gruvbox, the Geist typeface, custom themes, and user-chosen fonts.

## Decision

- From the kit, the app keeps only component structure, states and measurements. Colors, icons and name are our own. The visual rules (color recipe, type scale, surfaces, motion) are written from measured values; no source code, vector or asset is copied.
- Every color and font comes from a semantic token (`bg/app`, `text/primary`, `accent`, `font/ui`, `font/mono`). In the UI each token is a CSS variable; a theme is a set of values for the color tokens.
- Type, weights, radius, motion and sizes are tokens too, declared once in `ui/src/themes/scale.css`. Lints read that file and, in CSS and in inline styles, reject literal type, radius, shadow, duration and easing values, and a height or width literal that equals a size token.
- Themes are generated from a base color, an accent, a contrast and a light or dark kind. Default theme: Pard Dark, one of four Pard presets. The Ayu and Gruvbox themes also ship built in. Users can create, duplicate, edit and import themes, stored in `state.db`; a theme made with the generator keeps its inputs until a color is edited by hand.
- Shadows follow the theme's kind and are not editable.
- Typography: Inter for the UI and Geist Mono for code and git only (both SIL Open Font License 1.1). Users choose the UI font and the mono font independently, from the bundled fonts (Geist stays an option) and the ones installed on the system.
- Icons: the system (grid, stroke, color by meaning, a status circle that fills with progress) follows the reference product's approach, but the drawings are our own for status and priority; the rest is one family, Keyline, drawn so its ink is about the size of the text beside it (14 px box). No vector is copied from the kit.

Details, values and the Figma map are in [design.md](../design.md).

## Alternatives considered

- **A fixed theme, without tokens:** simpler at first, but switching themes later means hunting colors across every screen. Tokens cost almost nothing from day one. Rejected.
- **Importing VS Code themes:** attractive, since many people already have a favorite theme, but VS Code keys don't map one to one onto the app's tokens. Deferred until after milestone 11.
- **Inter, as in the kit:** a good typeface, but it is exactly the reference product's. Kept only as an option users can pick. (Reversed, see Amendments.)

## Consequences

- ESLint forbids literal colors (`#...`, `rgb(`) outside the tokens file, and literal type, shape and motion values outside the scale, inline styles included. Sizes are enforced more narrowly: only a height or width equal to a `--size-*` value, written as a whole value, is rejected; other sizes and spacing are not linted. A test checks that every theme has every token and passes AA contrast, and another does it over a grid of the generator's inputs.
- Themes stored before a token existed get it derived from their other tokens.
- The Ayu and Gruvbox values must be checked against their sources in milestone 0b.
- The Figma file must be converted (see "What to change in Figma" in [design.md](../design.md)).

## Amendments

- **2026-12-17** (icons, owner): the icons are one family, Keyline Icons (MIT), instead of Lucide and Octicons; the sidebar and every content icon beside 11 to 13 px text have a 14 px box. Why: Octicons filled their whole box and Lucide kept a margin, so some icons looked larger than the text and than each other. Details: docs/design.md › Icons.
- **2026-12-14** (visual foundation):
  - Themes are generated: Pard Dark replaces Ayu Dark as the default, with Pard Light, Ember and Tide. Why: a whole theme stays consistent and readable from three inputs, so users can make one without picking dozens of colors.
  - Inter replaces Geist as the default UI font; Geist stays an option. Why: the owner asked for the visual foundation measured in the surveys, and its type scale is tuned for Inter.
  - Type, radius, motion and size tokens added, with lints. Monospace narrowed to code and git. Why: one source of truth per value, enforced by machine.
  - Eight color tokens added; stored themes are upgraded by derivation, so no user theme breaks.
  - Enforcement after the audit: the scale lints read inline styles too, and `pard/no-literal-size` was added. It covers `height`, `width`, `block-size`, `inline-size` and their `min-` and `max-` forms, only where the whole value equals a `--size-*` token; spacing, other sizes and terms inside `calc()`, `min()`, `max()` or `clamp()` are not checked. Why: the decision said literal values were rejected, and for sizes and inline styles nothing did.
