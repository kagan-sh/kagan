# Themes

The window ships four themes: `night` (Night Engraving, default), `fjord`, `ember`, and `grey`. Each has a light and dark mode; **System**, the default, follows your computer's setting. A plugin can add themes, and you can write your own file. A theme's terminal and code blocks follow its mode, so a light theme's terminal has a light ground with readable text and colors.

## Change the theme

Open Settings (Cmd+,) → Appearance. Click a theme card, then select System, Light, or Dark. Hover a card, or move keyboard focus onto it, to preview; moving away restores your theme, and a click keeps the new one.

## Density

Appearance also has Density: Compact, Default, or Roomy. It scales the spacing and row/control heights of the theme: Compact is 75%, Roomy 125%. Text sizes and corner radii do not change.

```bash
kg preference set density compact
```

```bash
kg theme get
kg theme set fjord dark
kg theme set ember system
kg theme set night dark
```

## Make your own theme

1. Click **Copy <theme>** in Settings → Appearance.
2. Edit the colors in the file that opens and save.

kagan copies the current theme to `<id>-copy.json`; the window updates on save.

From a terminal:

```bash
kg theme new mine
kg theme new mine --from ember
kg theme set mine dark
```

`kg theme folder` prints `<data folder>/themes`. The file name is the theme id: lowercase letters, digits, and hyphens.

A theme file has `name`, a `light` palette (including the `sky` surface role), and a `dark` palette. Colors are `#RRGGBB`. Optional `highlight` sets review code colors, with `light` and `dark` in Zed's syntax format; without it, kagan keeps default code colors. Optional `look` sets density and type in pixels: spacing steps, the single corner `radius`, text sizes, and list-row and control-row heights. Without `look`, kagan keeps current numbers. Plugin web panels get the same spacing and sizes as CSS variables. Full example: [`docs/themes/ocean.json`](https://github.com/kagan-sh/kagan/blob/main/docs/themes/ocean.json).

A bad file keeps a quiet unpickable tile; Settings → Appearance names it in one notice above the grid with the parser's words in its tooltip. If the theme in use breaks, the window keeps the last good colors until you fix the file.

## Themes from plugins

A plugin can add themes with id `<plugin id>/<theme id>`, such as `kg theme set dev.kagan.theme/midnight dark`. Disabling the plugin returns to the default theme. Example: [`examples/plugins/theme`](https://github.com/kagan-sh/kagan/tree/main/examples/plugins/theme).
