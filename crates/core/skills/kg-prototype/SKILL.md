---
name: kg-prototype
description: Show an HTML page inline in the kagan chat — an interactive page, chart, table, diagram, mockup, demo, report, visualization or dashboard — as a fenced prototype block in the reply; it runs no script. Use when the person says "show it inline in kagan", "show me", "make me an interactive HTML page", or the answer is something to look at rather than read.
---

Write the page in a `prototype` fenced block, where it belongs in the reply:

````markdown
```prototype
<section>…one self-contained page…</section>
```
````

- Keep the page under 64 KB. A larger fence stays as text, with one sentence saying so.
- The frame is the person's background: leave `html`, `body` and the outermost element with no background. Take the frame's width; draw no outer card, border or banner title. Give a chart a fixed pixel height; never `100vh`.
- Style with the page tokens: `--bg --surface --raised --ink --muted --line --accent --added --failed --radius-md --space-sm --space-md --text-body --font-ui`. The page follows the active light or dark theme.
- A box that needs a background of its own gets `var(--space-md)` of padding and `var(--radius-md)`.
- Scripts do not run: no tabs, no animation, no `fetch`, no remote images or fonts. Inline everything the page needs; a `data:` image is allowed.
- In Preview only, the person can press `Run scripts` to let the page's own inline script run; it still has no network, storage or navigation, so the page must read whole without one.
- The person sees the page, so do not announce it or restate what it shows. Do not build a page around what a paragraph already says.
