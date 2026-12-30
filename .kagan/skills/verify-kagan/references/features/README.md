# Feature verification map

Use these files after the `verify-kagan` doctor preflight. Each feature file has the same four sections: the sub-features worth proving, how a person reaches them, how to drive them with `kg ui` / `kg browser` / `kg surface`, and gotchas that produce false proofs.

| Feature | File |
| --- | --- |
| Threads, sidebar, archive, questions | [threads.md](threads.md) |
| Chat transcript, composer, attachments, permissions | [chat.md](chat.md) |
| Terminal grid, input, selection, extra terminals | [terminal.md](terminal.md) |
| Browser tab, tabs, agent driving, passkey banner | [browser-tab.md](browser-tab.md) |
| Changes, diff review, comments, annotations, preview | [diff-review.md](diff-review.md) |
| Plugins, web panels, surfaces, plugin settings | [plugins-and-webviews.md](plugins-and-webviews.md) |
| Command palette, shortcuts, quick actions | [command-palette.md](command-palette.md) |
| Automations page and scheduled runs | [automations.md](automations.md) |
| Settings, themes, preferences, keymap, skills | [settings-and-themes.md](settings-and-themes.md) |
| Journeys crossing several surfaces | [multi-surface-journeys.md](multi-surface-journeys.md) |

Conventions:

- Read `kg ui snapshot --json` before clicking; ids are the same as `Name("...")` labels in the observed tree.
- Wait with `wait_snapshot`, `wait_label`, or `wait_value` from `scripts/smoke-scenes/common.sh`, or poll `kg ui snapshot --json`; never sleep as proof.
- Use `KG_DATA_DIR`, `KG_SOCKET`, `KG_NO_START=1`, and `--offscreen` on every app invocation. Never use the person's socket.
- On failure read `$tmp/failure-context.md`: it carries the failing step, last snapshot, browser console, screenshots, and log tails.
- Offscreen captures omit native webview pixels; say so instead of claiming webview pixels.
