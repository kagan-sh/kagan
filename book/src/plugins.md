# Plugins

Plugins extend the IDE. kagan ships with threads, a terminal, review, and the browser, and no plugins installed. Until you add an index, Settings → Installed suggests five kagan-sh plugins.

A plugin can add a tool, page, command, agent tool, skill, theme, or one status line. Nothing runs until you approve it; an agent cannot approve a plugin.

Small installable plugins: [`examples/plugins`](https://github.com/kagan-sh/kagan/tree/main/examples/plugins). To write your own, see [Build a plugin](build-plugin.md). Each tool or page is a named row in the **Plugins** shelf at the foot of the list ([The window](window.md#the-lists-foot)).

## Install

```bash
kg plugin install git:<url>@<ref> --plugin <name>
kg plugin install ./<folder>
```

kagan reads `kagan.json` before any plugin code runs, then shows an install card in that thread and in **Questions**. Read the powers and click **Install**.

A plugin can ask to:

- Run programs it names.
- Use the network.
- Use the clipboard.
- Read named folders in your home folder, or folders you select in its settings.
- Read and change your threads, or use its own database.
- Open and drive the Browser tab for a thread it names.

It can always read its own folder and change its own data folder. A plugin that can run `git` can use your git credentials, such as SSH keys and a GitHub token.

A git install stays at the installed commit. A folder install is a link, not a copy; edits apply on next load.

## Update

```bash
kg plugin update <id>
kg plugin update --all
kg plugin outdated
```

`kg plugin outdated` lists git plugins whose ref now names a newer commit; `kg plugin update --all` moves each of them. Settings → Installed has the same check as **Check for updates**, with **Update all** when some are behind. A plugin pinned to a commit is not checked.

A plugin built for kagan's old plugin UI (a `"view"` panel, `ui.overlay`, a string `ui.settings`, or a `kagan` floor before `0.27.0`) stays installed with its data folder, settings, secrets, approved powers, and record, but is outdated and never loads or contributes. Its Settings → Installed row says `Made for kagan's old plugin UI. Update it to a version for kagan 0.27.0 or later.` and offers **Update** on a git install. Update lists repository tags and picks the newest whose manifest matches the plugin and fits kagan 0.27.0 or later, then asks to approve it; when none fits it says `no version for kagan 0.27 yet`. Install and folder update refuse an outdated manifest.

If the new version wants more powers, kagan asks again, plugin by plugin. `kg plugin update --all` does not approve new powers: it moves plugins whose update keeps their powers and lists the rest under needs approval; update that plugin alone to approve it.

## Install from an index

A team can publish plugin names and git addresses in `.kagan/index.json` to install by name.

```bash
kg plugin index add git:<url>@<ref>
kg plugin search <text>
kg plugin install <name>
```

- `kg plugin index list` shows indexes; kagan searches the first one first.
- `kg plugin index remove <address>` removes an index.
- `kg plugin install <index>/<name>` installs from one index.
- Settings → Installed → Indexes does the same.

The install card shows the git address, commit, and index. It warns for a local folder or for an owner whose index you did not add. kagan saves the git address and commit, not the name; later index changes do not affect installed plugins.

## Enable, disable, or remove

Settings → Installed has a switch per plugin; a disabled plugin does not load.

```bash
kg plugin list
kg plugin enable <id>
kg plugin disable <id>
kg plugin remove <id>
```

A plugin id looks like `dev.kagan.hello`.

## What a plugin can change

A **tool** sits below the threads. A **page** replaces the center. A **right panel** is a tab in the right sidebar. Open the **Plugins** door and click a row to open it; click the row again, or **Close**, to return.

A plugin can offer to draw the thread list, the review, or both. Nothing changes until you pick it in Settings → Installed → Replace parts.

```bash
kg plugin use threads <id>
kg plugin use review <id>
kg plugin use threads kagan
```

`kagan` is the built-in. kagan always keeps its two doors, New thread, Questions, and the review buttons. Only kagan sends review comments to the agent.

A plugin can add one short status line to the [foot of the list](window.md#the-lists-foot). A line with a command is a clickable button; otherwise it is text only. Turn **Plugin status** off in Settings → Installed to hide every line, or turn that plugin off in Installed. Manifest details: [Build a plugin](build-plugin.md#status-line).

A plugin can also add a theme: [Themes](themes.md#themes-from-plugins).

[Keyboard shortcuts](keys.md#change-a-key) covers plugin keys. [Troubleshooting](troubleshooting.md#a-plugin-fails) covers logs and recovery.
