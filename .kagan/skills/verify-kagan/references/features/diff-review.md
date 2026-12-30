## Sub-features

- Right-panel Changes tab: scope (uncommitted/branch/commit), refresh on workspace/window activity, multi-repo and worktree selection, clean-repo fold.
- Full Review page: file index/tree, hunks, inline vs side-by-side, word wrap, resizing, syntax highlighting.
- Review comments and drafts: anchored side/range, add/edit/delete, viewed marks, Send review.
- Agent annotations (`kg diff annotate`), reply/dismiss, file annotation counts.
- Preview tab: text/Markdown/CSV/TSV/image, prototype fences with opt-in `Run scripts`, local file links.
- Overview/changes summary and change statistics.

## How to get to it (user POV)

- Open a thread with changes, open the right sidebar, and click `changes-header`; choose a scope chip (`changes-scope-branch`, etc.) and click a changed file or Open review.
- In Review, pick a file in the index (`review-file-<path>`), read the diff, select lines, add a comment, and use Send review when ready.
- From a chat, click Open in Preview or the local-link/preview affordance to view a file or prototype.

## Driving it with kg ui / kg browser

- Build a temp git repo with a base commit and branch changes; add a project and run a thread in `project-default` (the `review` and `multirepo` smoke scenes do this).
- Drive `changes-header` → scope → `changes-open-review`, wait for `review-file-index.html`, click `review-file-<path>`, and assert `review-title`/`review-position` labels/values.
- Use `kg diff list/show/annotate` (read/annotate ops) to verify backing state; comments/drafts are UI state until sent, so read them back from the review snapshot/export paths used by the app.
- For prototypes, open Preview, verify the inert state first, then click `Run scripts` and wait for the rendered result; for images/text check `kg preview show`/`kg preview image`.

## Gotchas

- The Changes tab updates only while shown (or with a review shown); a background snapshot may be stale until the tab is selected.
- Multi-repo changes include clean-repo summaries and per-repo worktree menus; a single-repo fixture does not exercise that path.
- Preview `Run scripts` is opt-in and resets to inert on thread switch, page change, or close; do not assume inline scripts ran before clicking it.
- Offscreen screenshots omit native prototype preview pixels; use the page-engine path or report the skip.
- Send review can paste into or move a thread; use a harmless fixture and verify side effects instead of assuming the thread is unchanged.
