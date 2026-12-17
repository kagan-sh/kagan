# Build a plugin

A plugin is how you extend the IDE yourself. It is a folder of JavaScript. kagan runs the files as they are. There is no build step.

**New plugin…**, in the header of **Settings → Installed** or the command list, opens the new-thread screen for the Personal project with one ask, **What should the plugin do?** Pick the agent, **Run as**, and the folder, or click another project in the list and the ask follows it with your words kept. **Build plugin** starts a thread whose first message asks the agent to load the `kg-plugin-authoring` skill and follow it. You can also create the folder yourself.

## Make a starter plugin

```bash
kg plugin new hello
kg plugin check ./hello
kg plugin install ./hello
kg plugin dev ./hello
```

1. `new` makes the `hello` folder, with a manifest, a job-loop entry module, a starter web page and type files.
2. `check` reads the manifest and the scripts. It refuses an outdated manifest, a missing web page, a script with a syntax error or a `gpui-*` import, and a `kagan/*` import the host does not export. It warns on an `<iframe>` or `<form>` in a page. It does not run the plugin.
3. `install` links the folder. Click **Install** on the card.
4. `dev` loads the plugin again after each save. Use a second terminal for other commands. A **Hello** panel door appears in the **Plugins** shelf; open it to show its page below the threads.

`kg plugin logs dev.kagan.hello --follow` shows errors and log lines. `kg plugin types ./hello` writes type files for your editor.

## The manifest

`kagan.json` describes the plugin and its powers. A manifest's keys include:

- `id`: the plugin id, such as `dev.kagan.hello`.
- `name`: the name.
- `version`: the version.
- `kagan`: the oldest kagan that can load it.
- `entry`: the main script, `main.js`.
- `instructions`: a short standing text for agents.
- `instruct`: when `true`, the plugin gets a job each time a program starts, and may append text for that start only.
- `schedules`: runs a job every so many minutes while kagan is open, for example `[{ "id": "sync", "every": 15 }]`. kagan loads the plugin for each run. A missed run is not made up.
- `powers`: what it can do. The starter asks for none.
- `commands`: commands you can bind to a key. `"header": true` with `"when": "thread"` puts the command at the top of the thread actions menu, above the thread's own rows. `"menu": true` with `"when": "thread"` lists it below the notifications.
- `ui.panels`: `"placement": "left"` is a left tool below the threads in the list. `"placement": "center"` is a page that replaces the work. `"placement": "right"` is a tab in the right sidebar. A panel names `"web"`, an HTML file in the plugin such as `ui/index.html`. A web panel draws that file. The page calls `window.kagan.post`/`request`; the script handles `page` jobs and replies or pushes with `kagan/panel`. See `examples/plugins/web-panel`.
- `tools` and `skills`: agent tools and skills. The starter has none.
- `ui.status`: one plain line in the [foot of the list](window.md#the-lists-foot). See [Status line](#status-line).

kagan refuses a manifest with an unknown key. `kg plugin check ./hello` reports those errors. [docs/plugin-api.md](https://github.com/kagan-sh/kagan/blob/main/docs/plugin-api.md) lists every key, power, and the JavaScript API.

[`examples/plugins`](https://github.com/kagan-sh/kagan/tree/main/examples/plugins) has a panel, a web panel, a sidebar, a review, a chat, a header command in the thread menu, a `kg` command, a theme, and a schedule that runs every minute.

## Status line

A plugin can put one short line in the foot of the list. In `kagan.json`:

```json
"ui": { "status": { "title": "Usage" } }
```

The title is 1 to 40 characters. It is the label before the value. Then, from `kagan/host`:

```js
import { setStatus } from "kagan/host";

setStatus("42% used", { tone: "busy", tooltip: "Tokens used this month" });
```

The text is one plain line of at most 120 characters. `tone` is `quiet`, `busy`, `needs`, or `failed`, and defaults to `quiet`. `tooltip` is optional, one plain line, shown when the line is hovered. `setStatus(null)` hides the line.

To make the line a button, name one of the plugin's commands in `ui.status`:

```json
"commands": [{ "id": "usage.refresh", "title": "Refresh usage" }],
"ui": { "status": { "title": "Usage", "command": "usage.refresh" } }
```

A click runs that command. It must have `when` set to `always`, which is the default, so the line can run with no thread on screen. When a thread is on screen, the command gets it, as it does for any `always` command.

A plugin that declares `ui.status` starts with kagan, so the line shows without opening a panel. Without `command` it is text only: no click. Turn **Plugin status** off in Settings → Installed, or turn the plugin off in Installed, to hide the line.

## Call another plugin

A plugin can ask another plugin to run a function and return JSON.

The caller lists that plugin in `powers.calls`. The install screen says it asks that plugin to do work. The other plugin lists the function name in `exports`. The caller uses `call(plugin, name, input)` from `kagan/host`. A call is refused when it is not approved, the other plugin is disabled, or the function is not exported. A call times out after 30 seconds.

## Thread events

A plugin can react when an agent turn or a tool call starts and ends. List the events it wants in `kagan.json`.

- `thread.turn.started` fires when a program's title shows a spinner as its first character.
- `thread.turn.ended` fires when that spinner ends, or the program stops or exits during it. The end says `completed`, `interrupted`, or `failed`. A quit writes none, and the next open writes `thread.turn.ended` with `interrupted`. A working mark later in the title, such as an hourglass after a plain prefix, does not start a turn.
- `thread.tool.started` fires when kagan hands an agent tool call to a plugin. It carries the tool's name and kagan's own id.
- `thread.tool.ended` fires when that reply lands, with the same id and `ok` or `error`. Neither event holds the input, the reply, an error text, or a plugin id.

## Share it

1. Commit the plugin and push it.
2. In the plugin folder, run `kg plugin share`.

`share` checks the plugin and checks that the remote has the commit. It prints an entry for your team index, `.kagan/index.json`, and a command a teammate can run without an index: `kg plugin install git:<url>@<commit> --plugin <folder>`.

The entry has the exact commit. To let updates follow a branch, change that commit to the branch name.

Each teammate approves the plugin on their own computer. [Plugins](plugins.md#install) explains the install card.

## Get listed on kagan.sh

To list a plugin on [kagan.sh/plugins](https://kagan.sh/plugins/), add the topic `kagan-plugin` to its GitHub repository. Nobody reviews the listings. Every install still shows the powers and asks first.

## Old plugin UI

A plugin made for kagan's old native plugin UI stays installed as **outdated**: it does not load or contribute anything, and Settings → Installed shows `Made for kagan's old plugin UI. Update it to a version for kagan 0.27.0 or later.` A manifest with a panel `view`, `ui.overlay`, string `ui.settings`, or a `kagan` floor before 0.27.0 is outdated. Update on a git install finds the newest tag that fits this kagan; folder installs and local updates refuse an outdated manifest.
