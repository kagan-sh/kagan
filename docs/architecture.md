# kagan architecture

Terms follow [CONTEXT.md](CONTEXT.md). Plugin shape: [plugin-api.md](plugin-api.md). Self-extend: [self-extend.md](self-extend.md).

## One program

One process per user holds the window, the database, and the plugin host. With no window open it keeps running; opening the app shows a window in that same process. `kg` run from a shell connects over a local socket (a Unix socket, or a Windows named pipe) and starts the process headless when none is running. The only adapter is in-process `Workspace::dispatch`. Nothing speaks a protocol beyond that socket.

## Async

GPUI's own executors only (`cx.spawn` on the foreground, `cx.background_spawn` for blocking work). No tokio. SQLite calls run on the background executor.

## Crates

Normal dependencies (dev-dependencies omitted). `cargo metadata` is the check. `kg-script`, `kg-watch` and `kg-kit` are leaves with no kagan edges, beside `domain`.

```text
kg ──► ui ──► plugins ──► core ──► store ──► domain     kg-script, kg-watch, kg-kit (leaves)
 │      │        │          ├──► terminal ──► process
 │      │        │          ├──► process
 │      │        │          └──► domain
 │      │        ├──► process
 │      │        ├──► domain
 │      │        ├──► script
 │      │        └──► watch
 │      ├──► core
 │      ├──► domain
 │      ├──► webview
 │      ├──► watch
 │      └──► kg-kit
 ├──► core
 ├──► plugins
 ├──► process
 ├──► kg-kit
 └──► domain

kg-webview ──► kg-kit

kg-protocol ──► terminal ──► process
     └──► domain
```

Each crate's public items are declared in its `src/lib.rs` (`kg` is `crates/kg/src/main.rs`). Read that file, not a copy here: the workspace lint `unreachable_pub` warns on a `pub` item that no other crate can reach.

`vendor/kit` (`kg-kit`) is the vendored GPUI Kit subset (`base`, `component`, `icons`) built as a workspace member with no `kg-*` edges; `ui`, `kg` and `webview` use it.

The window is GPUI code in `crates/ui`: `kagan/` and `terminal.rs`. `kg` opens it on macOS, Windows, and Linux. It has five parts. A title bar holds a button for each sidebar. A left sidebar lists projects and their threads, each with a status mark: a spinner while the thread is busy (CONTEXT.md) or stopping; an octagon with a cross when it failed; a circle with an exclamation mark when the thread needs the person; a check when it finished unseen; a muted dot when a live thread is idle, and a muted dash when the program has ended. The chosen thread's terminal paints the host's grid in process, read through `Workspace::grid`. The title bar names the thread and project and offers the thread menu, or Restore for an archived thread; a running thread stops from `Stop agent` in a chat or `Stop` in a terminal, the first row of that menu. A program that has ended names the cause and offers Start again, which runs it again in its folder when asked. Save diagnostics is in that thread's actions menu, and on the ended line when the program failed, was interrupted, or its screen was not kept in full. New thread names a program and a project. Add project opens the folder picker. Remove project asks before forgetting the project and all its threads; it keeps the project folder and removes managed worktrees through git without force. A plugin panel placed `left` is a **Tool** row in the **Plugins** shelf at the foot of the list, and its body sits below the threads in the list column while it is open. Opening its row again closes the body. A plugin panel placed `center` is a **Page** row in the same shelf, opening under one title and Close; the selected thread's terminal stays, and Close shows it again. When the person picks it, a plugin panel draws the thread rows or the review body in place of the built-in, and the host keeps the rail, questions, counts and the review footer. A review, a page, and Settings do not show together. Enter and Space do that only while Close has focus. `kg surface list`, `open`, and `close` are `SurfaceOp`. A right sidebar is a tab bar of Questions, Changes, Details, the open right plugin panels, the Browser, the extra terminals and Preview, with a `+` that opens the Browser, a terminal or a closed right panel. A thread can drive the Browser's one page through `UiJob::Browser`, and then the tab shows who drives it with Take back page instead of the address field. Details shows the shown thread's folder, program and git state through `ThreadOp::Details`. A plugin panel is a left tool, a center page, or a right tab. Questions lists pending questions of every thread through `ThreadOp::Interactions`, and standalone approvals. Changes lists the shown thread's changed files through `DiffOp::List`; a file opens the center review, with uncommitted, branch and last-commit scopes read through `DiffOp::Show`. Preview shows one file through `PreviewOp::Show`: text, Markdown, CSV/TSV, or a PNG or JPEG, read in core on the background executor and drawn read-only, with no editing, saving or fetching. The review saves viewed marks as a preference and pastes notes to the shown thread through `ThreadOp::Paste`. The command list lists every window command and plugin command with its live key, runs one from where the keyboard was, and searches threads through `ThreadOp::Search`, which reads each thread's kept rows through `Lines` on the background executor. The rail offers Manage plugins, which opens Settings → Installed; New plugin… in that page's header and in the command list opens the new-thread screen's plugin ask for the Personal project. When the window hides the right sidebar to keep the center at 480, its toggle draws those panels over the center's right edge, 320 wide, and leaves the thread's panel closed, so a wider window does not open it. One selected tab draws its body. A host-owned strip across the bottom shows a summary line, and a short log when opened, from workspace, attention, plugin-host and updater state the window already reads; it takes height, not a column width. The host may draw one approved status item per plugin at the strip's right. A plugin panel is an HTML page in the plugin folder served on `kagan-plugin://` and drawn through `kg-webview` when it opens; kagan has no native plugin view components or overlay. A page that fails to load or be served gives a replaceable slot back to the built-in and writes the reason to the plugin log. A question on a thread is answered through `Workspace::answer`. A standalone approval is answered through `Workspace::answer_standalone`. Questions are held while the person types (`Typed` from the terminal). The diff view is reachable with `kg diff` too, and plugins with `kg plugin`. `kg` opens the same window on Linux. The window reads threads through `Workspace` and observes its entities, so it does not poll SQLite. Its terminal sends keys through `ThreadOp::Input`, mouse reports through `ThreadOp::Report` (which keeps a scrolled view where it is), its size through `ThreadOp::Resize`, and its scroll, selection, copy and paste through `ThreadOp::Scroll`, `Select`, `Copy` and `Paste`. The grid it draws is the view the person scrolled to: the host keeps the history, the selection, and the scroll position. The terminal reads the host's screen as a grid built when it asks and the screen changed since the last grid; while the reader is parsing, it gets the last grid and the reader builds the next one after that chunk, so a read never waits on the pty. Scroll, selection and paste edits wait in a queue that the reader applies before its next parse, so a client never waits on the reader. A window thinner than 20 by 5 cells keeps the program's size. Settings takes over the window: both sidebars hide, and the center shows one scrolling page of Appearance, Agents, Keyboard, and Plugins, with no search or section menu; Esc or the gear goes back and restores both sidebars. Its controls save through the same Ops as `kg` (`Theme`, `Preference`, `PluginOp::Config`), and it reads the state those Ops change, so a change from either one shows on the page. The two sidebars resize by drag, and the left sidebar's open state and both widths are preferences (`main.left-sidebar`, `main.left-width`, `main.right-width`, one set per window; `main` is the window); the right panel's open state, chosen tab and plugin tabs belong to the shown thread. Shortcuts answer to the chord for their action: a saved override, else the default. Off macOS the default is Ctrl+Shift with the same key, so a bare Ctrl chord goes to the program. `FocusSidebar` moves the keyboard to the sidebar, where Tab moves between rows and Enter opens one. The macOS menu bar is `WindowOp`: About, Hide, Hide Others, Show All, Quit, Minimize, Zoom, and Close, plus Settings, the text actions, and the sidebar toggles. Quit from the menu, Cmd+Q, or the Dock asks when a program is running, then runs app shutdown, which ends programs still running. `kg window quit` does not ask. Close removes the window and leaves them running. A Dock click with no window opens it again.

Rules:

- Every user-visible feature is an `Op`. The GPUI shell, the CLI, and plugin HostModules call `Workspace::dispatch`. The CLI is derived from `Op`.
- Only `core` depends on `store`. `ui` and `plugins` reach it through `core`.
- `domain` has no GPUI dependency, so the CLI parses without starting GPUI.
- Each crate is tested through its interface: `store` on an in-memory SQLite, `core` and `ui` with GPUI's test context.

## Programs

A thread runs one program the person names, such as `claude` or `codex`, in the thread's folder. Core starts the program in a pty and keeps its screen. When the program ends, core keeps the final screen and the last 10,000 lines of scrollback without the pty, so the thread stays readable and input is refused. Once that screen has settled, core stores one replay of at most 4 MiB, tagged with the `Started` event of that run. Opening the app reads it back through the same screen parser. A crash while the program is still running stores no screen. The next open starts that thread again. When it cannot, the thread says no output was saved for that run. A stored row outside the geometry or the size bound is not turned into a terminal. The screen is released when the thread is deleted or its archive grace ends; the Kagan window is a client of that terminal. The cursor is not painted after the program has ended. Core records the program line on the thread. A program that cannot start leaves the thread failed with the reason. A program that exits with code 0 records `exited` and leaves the thread idle. Any other exit code, or a signal, records `exited` and `failed` and leaves the thread in `error`, which asks for attention. Stop marks the thread `stopping` and ends the program; once it has ended, the stop is recorded as `stopped` and the thread goes idle, with no attention. Turns come from the title spinner, not from the program's output: exit or Stop ends an open turn. Stopping a thread that is still starting leaves it idle. Opening the app starts again a thread that was still running. A thread left stopping is marked failed with "kagan quit while the program was running". Saved events, including old messages, still load.

## Attention

Status of other threads updates in the sidebar as it changes.

Leaving a thread does not keep an unsent line. A thread is the program in its terminal.

## Commands

Built-in thread commands include `stop` and `archive`. A thread's work is the program in its terminal.

## Versions

Pinned in the workspace `Cargo.toml`, and upgraded on purpose:

- `gpui-fast` is the only pinned git dependency: one rev of `kagan-sh/gpui-fast` patched on its crates in `[patch.crates-io]` (its platform, macOS, Windows and Linux crates come from the same rev). The workspace enables `windows-manifest-provided-by-host` because `kg` embeds its own Windows manifest, and `crates/ui` adds `offscreen`.
- The window runs on GPUI Fast on macOS, Windows and Linux. `kg-kit` is the vendored GPUI Kit subset (`vendor/kit`, with upstream repository and rev in `vendor/kit/UPSTREAM`); `ui`, `kg` and `webview` use it for base, components and icons. `kg-script` is the in-repo GPUI-free QuickJS host for plugins. A plugin's HTML web panel is served from the plugin folder on `kagan-plugin://` through `kg-webview`; `kg-webview` owns the macOS `WKWebView`, Linux WebKitGTK and Windows WebView2 backends and depends on no other crate in `crates/`. There is no plugin component catalog, no general plugin browser and no address bar.

## Core interface

`kg` uses `<home>/.kagan` when `KG_DATA_DIR` is unset. `Workspace::open(data_dir, cli_path, socket, cx)` returns a GPUI task that opens the database, restores the entity snapshots, recovers interrupted runs and installs the global. `cli_path` is the running `kg` executable. `socket` is where this app listens for `kg` (`KG_SOCKET`), or none. `Workspace::global(cx)` returns its entity. `Workspace::dispatch(op, cx)` returns `Task<Result<OpResult, OpError>>`; dropping a caller's task does not cancel an accepted operation.

`Workspace::project`, `thread` and `environment` return retained entities by domain id. Each entity exposes its domain `record()`. Observe the workspace for changed snapshots, or subscribe to `WorkspaceEvent::Event` for persisted thread events and `Changed` for other changes. `Open` asks the application to open a native window. The application subscribes before it starts plugins, and retains that subscription even when it has no window.

A method that exists only for tests is behind `cfg(any(test, feature = "test"))`; every other public `Workspace` method is public API.

SQLite has one background worker on GPUI's executor. Opening the app starts again a thread that was still running. `kg-terminal` reports how a program ended (`Exit`: its code or signal), read without reaping the child; core records it as `exited`, and `stopped` for an explicit Stop. A thread left active or starting is started again. A thread left stopping is marked failed with "kagan quit while the program was running". A settled screen is kept across that restart; a screen from a program that was still running is not. Saved events still load. A data directory from a newer kagan, or from a pre-release build, is refused before any write. `kg diagnostics export` writes a local file and does not include terminal contents. It lists each thread's id, status, and structured cause, whether a screen was kept, and each plugin's id, kind, version, and warn and error counts. The counts come from the plugin host through `PluginRequest::Logs`; with no host, each plugin says `not read, no plugin host`. Titles, end text, plugin sources, and plugin log messages are omitted.

`Run` starts a thread whose stored provider is the program line, and starts that program in the thread's folder. `Input`, `Resize` and `Screen` are `Op`s on the running program's terminal, and `WorkspaceEvent::Screen` says a screen changed. A clean exit records `exited` and leaves the thread idle. A failed exit records `exited` and `failed` and leaves the thread in `error`. Stop marks the thread `stopping` and ends the program; once it has ended, the stop is recorded as `stopped` and the thread goes idle, with no attention. Turns come from the title spinner: exit or Stop ends an open turn. Stopping a thread that is still starting leaves it idle. Opening the app starts again a thread that was still running. A thread left stopping is marked failed with "kagan quit while the program was running".

New worktrees live under `<data>/worktrees/<project>/<requested-branch>` and personal folders under `<data>/personal/<title>`, with safe lowercase names and numeric suffixes for collisions. Names with no usable characters fall back to the id. Projects with the same name share the project folder; their worktree names are kept distinct. Existing paths stay unchanged. Project checkout environments are unmanaged. Git worktrees and personal environments are managed; the environment record carries its provider. A personal folder is never retired by archive or the grace; only `ThreadOp::Delete` removes it, after a person approves a question that names the folder and its contents, and only when no other thread, project or environment is in or on it. The check and the deletion are one commit (the folder is marked `destroyed` in it), and `Run` and project add refuse a folder that is being removed. Startup finishes a removal a restart interrupted. A managed environment that a restart finds half made, with no thread on it, is destroyed and its folder removed by the first sweep. Archive stops a thread after 10 seconds, including its lifecycle dependents and the threads nested under it. Deleting a thread from the socket waits for a person: the calling thread (`KG_THREAD_ID`) gets a pending interaction, and with no thread `Workspace::ask_for_person` shows a standalone question. A click in the window uses that standalone question. Declining deletes nothing. Archive, unarchive and stop do not ask, and the archive dialog stays a window preference. A managed worktree retires 10 seconds after it has no unarchived threads; reuse and unarchive clear retirement. The grace deadlines persist, and GPUI timers check them after restart. Retiring a managed worktree removes its folder; its git branch stays so Restore can attach it again. The open right sidebar re-reads the changed-file list every two seconds. `kg environment changes`, `pull-request` and `open` were removed as unused. Parentage does not control deletion. The first sweep after startup removes again, the same way, each destroyed managed environment whose folder is still there because a restart interrupted its removal or a setup rollback could not remove it; a refused removal becomes `error`.

`kg mcp --thread <id>` is still the per-thread MCP bridge for plugin tools. One request is one JSON line of at most 1 MiB; a longer line is answered with a JSON-RPC error and its rest discarded, so a client cannot grow the bridge.

Core stores the validated `ThemeSettings` id and mode. UI owns theme files, colors and live reload.

The Browser tab shows one web page. A thread's `BrowserOp` reaches that page through `UiJob::Browser`; `ui` owns the page and who drives it, and `core` only forwards. `openUrl` still opens the system browser. A `downloads` key or `powers.spawn` is refused; no plugin used them, and `process.run` stays. `plugins` serves thread Tools, CallTool and plugin operations through `Workspace::set_plugin_host`, a plain function, so core never depends on it. Without it, Tools returns an empty list, CallTool returns not-found, plugin operations return unavailable, and `Logs` returns no counts. Plugin install, update, reload and remove, and thread delete carry the calling thread (`KG_THREAD_ID`); approval is a pending interaction on that thread. Only the person in the app can answer it through `Workspace::answer`, a non-Op core method; a plugin cannot approve its own install or a thread deletion. Archive, unarchive and stop do not ask. `kg plugin dev` uses the same Reload approval. Without a calling thread, `Workspace::ask_for_person` exposes an in-memory approval to native UI; `Workspace::answer_standalone` answers through the same serialized request loop. Restart cancels standalone requests. A person-only question raised by a socket command goes when that command stops, and its op fails without acting. Neither answer method is an Op or a plugin export. A pending interaction in the thread shows its options. Every answer is an `answered` event on the thread: the option id and the interaction's title. A permission question shows Cancel and Approve. Delete and Remove show Cancel and that verb. Each option carries a role: Cancel is `safe`, the window focuses the safe option, and the verb of a removal is `destructive`, drawn as a danger. Synthetic `kg ui` input still cannot answer. Installed plugins and the powers a person approved are core records.

The native window is an `Op` (`Ui`). UI registers `Workspace::set_ui_driver` in `kg_ui::init`. Snapshot, click, type, key, scroll and screenshot run on the main thread through `Window::dispatch_event` (not OS events). Click and scroll first bring a clipped target into view by sending wheel events at a visible recorded ancestor. Synthetic dispatch sets a marker that person-only answer handlers ignore. On macOS a screenshot renders the window's own scene and composites visible page pixels, without focusing the window or asking for Screen Recording; Windows captures a visible window.

A thread environment's diff is an `Op` (`Diff`): the changed files, one file, and the commits that can be reviewed. Scopes are uncommitted, the branch against a base, and one commit. Diffs run off the UI thread and are cached per scope. A missing git and a missing base are errors. The view never edits the worktree. `file.changed` and `file.read` have no producer and no reader in the window; they stay in the event type list so old logs load. The review page reads one file's diff through `DiffOp::Show`. Nothing is marked as changed by an agent.

## Design invariants

Load-bearing "why" rules that stay true when the code around them changes.
`docs/behaviour.md` states the current rule; this section states why it is shaped this way.

### Core and storage

- SQLite is the truth; GPUI entities are rebuilt when the app opens. One background worker serves SQLite on the GPUI executor; the window observes entities and never polls.
- A workspace refresh reads under a generation that every local change to refresh-owned state bumps, and discards a snapshot whose generation moved while it loaded. A stale refresh answers its callers and retries once immediately, then waits a short coalescing delay before reading again, so it converges to SQLite when activity pauses without overwriting newer state, resurrecting a removed entity, or spinning in a tight loop.
- Blocking HTTP waits (update checks and downloads, usage reads) run on their own threads, never GPUI's shared background workers, so a slow reply cannot delay unrelated background work.
- The event log is append-only. A rewind hides rows from reads but keeps them in the store.
- A data directory from a newer kagan, or a pre-release build, is refused before any write.
- Archive and worktree removal share one 10-second grace. Both deadlines persist across restarts; archive stops the run but never deletes files.
- Only folders kagan created are ever removed, and a personal folder only by Delete after the person approves it. The readiness check and the removal are one commit. A dirty worktree is never force-removed: the removal is refused, the reason is stored and shown, and Remove again runs only while that error stands.
- A restart starts again any thread that was still running; a thread left stopping is marked failed ("kagan quit while the program was running"). A settled screen is kept (10,000 lines, one replay of at most 4 MiB); a screen from a program that was still running is not.
- Quitting ends programs. On macOS, closing the window leaves programs running and a Dock click reopens it; on Windows and Linux, closing the last window quits.
- HTTPS goes through the system curl; loopback HTTP is in-process. Fetch and downloads refuse system proxies; the updater and usage meters use them.

### ACP and terminal

- The host owns every thread terminal. Clients never see raw output: they ask for a grid, send keys and sizes, and hear screen events at most about 30 times a second. A read never waits on the pty; scroll, selection and paste edits wait in a queue the reader applies before its next parse.
- An idle ACP chat waits on its agent's line channel and connection with no polling timer or wake until a line or connection event arrives; after the agent stops writing, shutdown still drains the connection for up to two seconds.
- Writes are bounded: 4 MiB of queued input per program, 1 MiB per message, 10,000 lines and 2,000,000 cells of history. The cursor is not painted after the program ends.
- A thread is either terminal (pty, the default) or a chat (no pty): an ACP agent, or Pi's RPC mode for `pi`. One prompt runs at a time; while a chat reply runs, sends wait in a 32-deep persisted queue and drain oldest-first. Steer sends one row now and cancels the running turn.
- A chat's program speaks ACP, or Pi's RPC for `pi`. Both clients feed one `AcpEvent` channel, so the transcript, queue, questions and options have one path above it, and the stored link stays `acp`.
- Turns come from the title spinner (busy versus plain), not from program output. Exit or Stop ends an open turn; stopping a thread that is still starting leaves it idle.
- Edit and continue prefer the agent's native fork where a fork point exists. Where none exists they fall back to a fresh session: the stored log keeps a rewind or a copied history plus a notice, and only the wire carries a bounded summary of visible turns. Folder, options and held messages are unchanged.
- Every thread program gets `KG_*` variables and `kg` first on `PATH`. Agent integration adds per-program flags, servers and skill paths on top; the person can turn the extras off and the variables stay.

### Plugins and isolation

- Each plugin runs in its own QuickJS VM through `kg-script`, driven on GPUI's executors: JavaScript slices run on the foreground executor and host I/O on the background executor (`localStorage` persists synchronously because its API is synchronous). The synchronous part of load has a 5 s budget; each synchronous slice of a job, event, timer or page call has 50 ms; more than 30% of any sliding 5 s of UI-thread time stops the script; a failed load is unloaded at once (continuations never run; processes, sidecar, watches and downloads close), its row says why, and it stays unloaded across restarts until the person reloads, re-enables or updates it. Each plugin is limited to 64 MiB of memory and 1 MiB of stack, and heavy work belongs in `process`.
- Plugin loading is single-flight: concurrent loads share one script and one job set, no window is opened, an unload in between rejects every waiter, cancels in-flight fetches and downloads, and stops timers, and a dropped host closes what it opened.
- Core never depends on plugins: the host is installed through a plain setter, and without it tools read empty, calls read not-found and log counts read unavailable.
- Plugins never depend on the UI toolkit or `kg-webview`: the UI installs the host theme reader and page-store remover as hooks, and without a UI plugins use light theme mode and treat page stores as removed.
- Only the person approves. Answering is never an `Op` and never a plugin export; synthetic `kg ui` input can never answer, and a plugin can never approve its own install or a deletion. Delete and remove ask; archive, unarchive and stop do not.
- An install is pinned to its recorded git commit, and wider powers, new or rescoped agent tools (name, scope, description or input schema), changed CLI command names or usage, and changed instructions or skills text ask again. No `downloads` key and no `powers.spawn` exist; `process.run` stays.
- Plugin folders are private: `<data>/plugins`, `<data>/plugins/<id>` and its `data/` are created 0700 on Unix and tightened on load. Reload runs only local plugin code; a git install updates from its pinned commit.
- A manifest declaring a native plugin view (`ui.panels[].view`), `ui.overlay`, string `ui.settings`, or a `kagan` floor before `WEB_UI_SINCE` (`0.27.0`) is outdated: it stays installed and visible in Settings → Installed, `kg plugin list` (`state: "outdated"`) and `kg status` warnings, contributes nothing and is never loaded. Install, folder update and check refuse it with `OLD_UI_SENTENCE`; Update on an outdated git install resolves the newest tag whose manifest fits and matches, with the usual approval card, or fails with `no version for kagan <major.minor> yet`.
- Fetch refuses IP literals. Manifest entries, tool inputs and script folders refuse symlinks and verify the canonical path stays inside the plugin. The run environment drops `KG_*` and `KAGAN_*`, host tokens, socket variables, `GIT_*` and tool-injection variables; each of stdout and stderr is capped and every timeout is bounded.
- A sidecar lives no longer than its plugin's load, and the host never polls it. It is one owned process tree on the per-load `Processes` entity, so unload, disable, reload, quit, and a failed load kill it with the plugin; a crash waits on the child's exit and the restart backoff uses the only timer.
- Teardown runs only when the base commit holds the same file and the stored script consent allows it, else it is skipped with a notice. Git calls carry config-execution guards and `--end-of-options`, reject leading-dash revisions, and validate `.git` pointers with back-references before mounting. Saved icons are parsed as data with strict size, element and reference limits.
- One watch thread serves every plugin. It sleeps in the kernel and wakes only for a change or a control message; it sets a timer only while a burst settles. A watch says only which granted path changed.
- Updates stage into random private paths with pinned helper binaries; HTTP loopback and test URL overrides exist only in test and debug builds. Sockets check the peer user and the folder ownership; the data folder refuses links and foreign owners; a thread ask stays on its bound thread.

### UI and WebView

- The window runs on GPUI Fast on macOS, Windows and Linux. Plugin JavaScript runs in `kg-script`, and the UI draws every plugin page below through `kg-webview`.
- The Browser is one page owned by the UI and driven through `UiJob::Browser`; core only forwards. Its profile is persistent inside the data folder with clear-browsing-data support, so logins survive tab closes and restarts.
- Plugin pages stay isolated from that profile: web panels run private by default with a per-plugin store, serve the plugin folder on `kagan-plugin://`, carry no address bar, and open no popups, downloads or pickers.
- A plugin web panel opens only an allowed grant: scheme, case-insensitive host and effective port must match exactly, except that a loopback `127.0.0.1` grant also covers `localhost` and `*.localhost` names on its port; remote grants stay on HTTPS and loopback grants on HTTP to their own port, and the panel policy never downgrades to plaintext. `load` requires a granted http or https address, while in-panel navigation also permits `about:blank`, `about:srcdoc` or a `blob:` URL of an allowed origin; no other scheme or host is allowed.
- Prototypes and previews are inert: no scripts, no network, no storage, policy before markup, navigation and windows refused.
- Review, preview and diff never edit the worktree and read off the UI thread; the view never marks files as the agent's. Status items are host-drawn text with an optional command; plugin UI is web pages only, with no native views, components or overlays.
- Host-to-page messages reach a panel's page only while its address stays the plugin's own origin; a page showing a granted remote address is snapshot-only and gets none. Linux IPC messages carry a per-view top-frame token the shim injects, so a subframe's direct message is refused.
- On macOS, `WKWebsiteDataStore.removeDataStoreForIdentifier:completionHandler:` dispatches its completion handler onto `WTF::RunLoop::mainSingleton()` without initializing WebKit first, so `kg-webview` warms WebKit once with `nonPersistentDataStore` on the main thread before removing a store.

### Testing and hygiene

- Tests run sealed on macOS and Linux through the nextest wrapper: empty git config, fresh home, system-plus-Cargo `PATH` with no login shell, `TMPDIR=/tmp`, UTC, no inherited thread variables, unpinned default branch. Windows runs unsealed.
- Every user-visible feature is an `Op`; the CLI derives from it. Errors are typed and matched by kind, never by another crate's message text.
- History stays searchable because old event types and preferences still load even after nothing writes them.
