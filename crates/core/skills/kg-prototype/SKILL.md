---
name: kg-prototype
description: "Show an HTML chart, diagram, table, mockup, or dashboard inline in kagan chat as a fenced prototype block instead of /tmp HTML or ASCII art."
---

# Inline Prototypes (` ```prototype `)

You are running inside the **kagan desktop IDE**. kagan renders a fenced `prototype` HTML block **directly inline in your chat reply** (and lets the person open it in the Preview tab).

## Prefer kagan inline prototypes over workarounds (DO / DON'T)

| Need | DO (use kagan) | DON'T |
| --- | --- | --- |
| A matching visual plugin tool is installed (e.g. Canvas for drawing/diagrams) | Use the installed plugin tool first (see plugin tools / `kg-plugin-commands`) | Do not fall back to a prototype fence when a matching plugin tool is offered |
| Show a chart, diagram, mockup, dashboard, comparison table, or visual report | Emit a fenced `prototype` HTML/CSS/SVG block directly in your reply | NEVER write `/tmp/*.html` and ask the person to open it; do NOT fall back to ASCII art |
| Answer a short question that reads fine as plain prose | Reply in normal markdown text | Do NOT wrap a plain paragraph in a `prototype` block |
| Interactive visual that needs scripts | Make the HTML/CSS/SVG read completely **without** scripts (inline `<script>` only runs if the person clicks `Run scripts` in Preview) | NEVER rely on `<script>`, `fetch`, remote CDNs, or JS tabs to show the core content |

## Exact format

Put the `prototype` fenced block right where it belongs in your reply:

````markdown
```prototype
<section>…one self-contained HTML + CSS/SVG page…</section>
```
````

## Hard constraints (follow every rule)

- **Size & fencing:** keep the block under **64 KB** (larger fences render as plain text); aim under **~50 KB** for a safety margin below the cap, and **never** emit a ` ````html ` fence instead of a ` ````prototype ` fence. Close the fence—unclosed or empty blocks render as plain text. If the HTML itself contains triple backticks, open and close the block with four backticks (` ````prototype `). Inline frames are **360 px tall** with internal scrolling, and one window keeps at most **3 prototype frames** (a fourth drops the oldest), so size each visual to fit or scroll inside.
- **Transparent frame:** leave `html`, `body`, and the outermost container with **no background**, no outer card, no outer border, and no redundant banner title. Take the full frame width. This overrides any general dark-background styling habit: never paint a background on `html`/`body` or override kagan's theme ground.
- **Heights:** give charts and SVGs an explicit fixed pixel height (e.g. `height: 240px`); **never** use `100vh` or `height: 100%`.
- **Theme tokens:** style with kagan's built-in CSS tokens so light and dark themes work automatically:
  `--bg` `--surface` `--raised` `--ink` `--muted` `--line` `--accent` `--added` `--failed` `--radius-md` `--space-sm` `--space-md` `--text-body` `--font-ui`.
- **Inner cards:** any box that needs its own background gets `padding: var(--space-md)` and `border-radius: var(--radius-md)`.
- **No external loads or auto-scripts:** inline all CSS and SVG (`data:` images are allowed). No remote fonts, remote images, `fetch`, storage, or navigation.
- **No narration:** the person sees the rendered prototype directly—do not announce "Here is a prototype" or restate every number it already shows.
