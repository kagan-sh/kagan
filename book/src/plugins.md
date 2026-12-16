# Plugins

Plugins are how you extend the IDE. kagan ships with threads, a terminal, review, and the browser. It ships with no plugins installed. Until you add an index, Settings → Installed suggests five kagan-sh plugins.

A plugin can add a tool, a page, a command, an agent tool, a skill, a theme, or one status line. Nothing from a plugin runs until you approve it. An agent cannot approve a plugin.

Small plugins you can install and read are in [`examples/plugins`](https://github.com/kagan-sh/kagan/tree/main/examples/plugins). To write your own, see [Build a plugin](build-plugin.md). Each tool or page is a named row in the **Plugins** shelf at the foot of the list. [The window](window.md#the-lists-foot) explains the shelf.

## Install

```bash
kg plugin install git:<url>@<ref> --plugin <name>
kg plugin install ./<folder>
```

kagan reads `kagan.json` before any plugin code runs. kagan then shows an install card in that thread, and **Questions** lists it. Read the powers and click **Install**.

A plugin can ask to:

- Run programs it names.
- Use the network.
- Use the clipboard.
- Read named folders in your home folder, or folders you select in its settings.
- Read and change your threads, or use its own database.
- Open and drive the Browser tab for a thread it names.

It can always read its own folder and change its own data folder. A plugin that can run `git` can use your git credentials, such as SSH keys and a GitHub token.

A plugin from git stays at the commit you installed. A folder install is a link, not a copy. Your changes apply the next time the plugin loads.

## Update

```bash
kg plugin update <id>
kg plugin update --all
kg plugin outdated
```

`kg plugin outdated` lists the git plugins whose ref now names a newer commit. `kg plugin update --all` moves each of them. Settings → Installed has the same check as **Check for updates**, with **Update all** when some are behind. A plugin pinned to a commit is not checked.

A plugin built for kagan's old native plugin UI (a `"view"` panel, `ui.overlay`, a string `ui.settings`, or a `kagan` floor before `0.27.0`) stays installed but is marked outdated and never loads. Its row in Settings → Installed says `Made for kagan's old plugin UI. Update it to a version for kagan 0.27.0 or later.` and offers **Update** on a git install. Update lists the repository's tags and picks the newest one whose manifest matches the plugin and fits kagan 0.27.0 or later, then asks to approve it; when none fits it says `no version for kagan 0.27 yet`.

A plugin built for kagan's old native plugin UI shows as outdated in Settings → Installed with `Made for kagan's old plugin UI. Update it to a version for kagan 0.27.0 or later.`; it does not load or contribute anything until you update it. Update finds the newest tag that fits this kagan, or says there is no version yet. Install and folder update refuse an outdated manifest.

A plugin built for the old native plugin UI shows as outdated instead of loading. Settings → Installed shows its update sentence (`Made for kagan's old plugin UI. Update it to a version for kagan 0.27.0 or later.`); update a git install to let kagan pick the newest fitting tag, or replace a local folder. Installing or updating to an outdated manifest is refused.

If the new version asks for more powers, kagan asks you again, plugin by plugin. `kg plugin update --all` does not approve new powers: it moves each plugin whose update keeps its powers, and lists each one that adds powers under needs approval; update that plugin alone to approve it.

## Install from an index

A team can publish plugin names and git addresses in `.kagan/index.json`, then install by name instead of pasting an address.

```bash
kg plugin index add git:<url>@<ref>
kg plugin search <text>
kg plugin install <name>
```

- `kg plugin index list` shows your indexes. kagan searches the first index first.
- `kg plugin index remove <address>` removes an index.
- `kg plugin install <index>/<name>` installs from one index.
- Settings → Installed → Indexes does the same.

The install card shows the git address, the commit, and the index. It shows a caution for a local folder, or for an owner whose index you did not add. kagan saves the git address and the commit, not the name. A later change to the index does not change your plugin.

## Enable, disable, or remove

Settings → Installed has a switch for each plugin. A disabled plugin does not load.

```bash
kg plugin list
kg plugin enable <id>
kg plugin disable <id>
kg plugin remove <id>
```

A plugin id looks like `dev.kagan.hello`.

## What a plugin can change

A **tool** sits below the threads. A **page** replaces the center. A **right panel** is a tab in the right sidebar. Open the **Plugins** door and click the row to open it, and click the row again, or **Close**, to return.

A plugin can offer to draw the thread list, the review, or both. Nothing changes until you pick it in Settings → Installed → Replace parts.

```bash
kg plugin use threads <id>
kg plugin use review <id>
kg plugin use threads kagan
```

`kagan` is the built-in version. kagan always keeps its two doors, New thread, Questions, and the review buttons. Only kagan sends your review comments to the agent.

A plugin can put one short status line in the [foot of the list](window.md#the-lists-foot). A line with a command is a button that runs that command. Otherwise you cannot click it. Turn **Plugin status** off in Settings → Installed to hide every line, or turn that plugin off in Installed. [Build a plugin](build-plugin.md#status-line) shows the manifest.

A plugin can also add a theme. [Themes](themes.md#themes-from-plugins).

[Keyboard shortcuts](keys.md#change-a-key) explains plugin keys. [Troubleshooting](troubleshooting.md#a-plugin-fails) covers logs and recovery.
