# Behaviour

What each `Op` does, one rule per line, for a reader who has the `Op` signatures and not the implementation. If this file and a test disagree, the test is right and this file has a bug.

Sources, in order: [CONTEXT], [book:page], [docs:file], [op/] (the `crates/domain/src/op/` modules), [event.rs], [record.rs]. Help text is the CLI contract in [book:cli].

A missing id is `not-found`. A bad argument is `invalid`. A pinned setup script that changed before Start is `setup-changed`. A keymap chord another action holds is `conflict`, and names that action. A write past a program's input budget is `full`. Every other refusal is `failed` [op/]. An `Op` request uses the kebab-case name and camelCase fields, like the `OpResult` reply.

## Window shell

- The window has no title bar and no status bar. Its ground is the `sky` role, one step darker than `bg`; the thread list sits on it, and the work is one lifted page in `bg` at the one 8 px radius, 8 points from the window's top, right and bottom. The list's top row holds New thread, Search threads, List options and Hide list (`ToggleSidebar`); the Hide list door is a Tab stop beside List options; a needs-you banner names the next thread (`NextThreadNeedingYou`); its last two rows are Archived, while a visible thread is archived, and Add project. Archiving a row that holds the keyboard, or whose menu does, moves the keyboard to the next row, or to the list when no row is left. Under one hairline the foot closes with two named doors on one 32-point line, `kagan` at the left and `Plugins` at the right with its count: `kagan` opens Usage, Skills, Automations, Manage plugins… and Settings… with their keys, and `Plugins` opens the shelf, one named row per plugin left tool or page with its mark and Tool or Page, one plugin's tool and pages together in that plugin's own order, a row drawing its panel's icon, then its plugin's icon, then its title's first letter, each row's tooltip naming its plugin, eight rows then a scroll, with Manage plugins… and `No plugins yet.` at zero; Manage plugins… is the cursor's last row, so Enter reaches it at every count. The `N working` activity log, the usage control and the update line stay above the hairline. The list's scroll thumb has a 6 pt right gutter, so rows, their controls and dividers end before a 2 pt hairline thumb.
- The right panels are a drawer on the sky beside the page, 280 points until its left edge is dragged (the width is saved, and the page keeps its 480-point column), 8 points from the page and the window, closed by default for each thread unless `drawer-default-open` is on. `ToggleRightSidebar` (Cmd+Option+B) and one panels door open and close it: while the drawer is drawn the door is its tab row's last control, at the column's top-right on the row's line and 12 inside the column, the inset the list's Hide door keeps from the list's right edge; while it is closed the door is the page header's last control on every page, disabled with its reason in the tooltip where nothing can open it, and carries `N waiting` for the questions that wait, else `N changed` for the shown thread's changed files. Settings hides the drawer and its door says so. The tab row ends with a `+N` overflow control named `More tabs`, drawn only while tabs hide and listing every tab whole, then a dedicated `+` control named `Add panel` that lists Browser, Terminal and the closed right panels, then Full screen. The page header reserves the toggle's room only when its sidebar is hidden; with a sidebar docked its heading and actions align to the page's inset. It is drawn beside a thread's own page, a review, or a center plugin page declaring `"follows": "thread"` (which keeps its thread's right-panel tabs, including Changes, Details, Browser, Terminal and Preview); any other page that is not a thread's own hides it until the thread comes back, unless that page is a plugin's and the drawer is the right panel it mounts. It sits beside the work when the page has room for a 480-point column; a waiting question on a page that is not a thread's own takes that column, and otherwise the drawer overlays the page.
- A theme has a `sky` role, one `radius` (8) and the caption, body, title and display type sizes (11, 13, 15 and 28); `type.small` is gone and `--text-small` on plugin pages carries the body size.
- A running terminal wakes the host when its screen, title or exit changes instead of polling; output that leaves the screen, title and modes as they were neither marks the screen changed nor wakes the host, and a change wakes it once until taken; a terminal shown while the watcher already runs wakes it once, so a title or screen change that lands before the terminal registers its wake is seen. A screen change schedules no follow-up wake by itself; an idle terminal with no open turn or pending submit sets no repeating timer, and a turn's quiet deadline wakes it only when due. Screen events still follow a change at most about 30 times a second while output streams. The drawer's Changes and Details refresh on their poll only while that tab is shown, or Changes while a review is shown; the local link under a terminal follows its screen output.

## Questions for the person

All questions answered by the person on 2026-10-08.

## Thread

A thread is one program running in one environment, with a status (`pending`, `idle`, `starting`, `active`, `stopping`, `error`) and an append-only event log [CONTEXT]. The program line is stored on the thread. A workspace refresh discards its loaded snapshot when refresh-owned local state changed while it loaded, retries once immediately, then answers its callers and retries after a short coalescing delay, so a newer thread status, run ending, title or deletion stays and the workspace converges to SQLite when activity pauses. An idle ACP chat waits on its agent's lines and connection with no polling wake until a line arrives; after the agent stops writing, the connection still drains for up to two seconds. Unread means its attention is newer than its last read [CONTEXT]. `Stop`, `Cancel`, `Archive` and `Delete` act on the id the command names, or on the thread that runs the command with `--self`; an id that only `KG_THREAD_ID` filled is refused, so an empty variable never names the caller. Every other thread command still takes its id from `KG_THREAD_ID`.
- A workspace snapshot is shared by reference across repeated reads until its generation moves on a local change, a thread event timestamp, or a refresh. The bounded event bus mirrors persisted thread events, changes and screen dirtiness to subscribers; a slow subscriber sees `Lagged` and resyncs from the newest snapshot.

### `Get`, `Metadata`, `Events`, `Interactions`

- **Allowed when**: the thread id is known [book:cli]. These reads are allowed in every status, including an archived thread [person 2026-10-08].
- **Shows**: `Get` returns the thread; its `updatedAt` is the time of its newest event or status change [record.rs] [op/]. The stored provider is the program line [record.rs] [op/]. A plugin's own thread record omits the program; its `agent` names a known agent with a bundled mark and `agentMark` is that mark's path, or both are null [docs:plugin-api]. `Metadata` that plugin's value on the thread [book:cli]. `Events` the log after `after_seq` and before `before_seq`, in `asc` or `desc` order, and of one type when `kind` names it: one page of 200 events when no limit is named, 1000 at most unless the read asks for `all`, which is the whole log [book:cli]. The types are `created`, `started`, `exited`, `stopped`, `idle`, `waiting`, `failed`, `archived`, `unarchived`, `deleted`, `turn.started`, `turn.ended`, `message`, `thought`, `plan`, `usage`, `options`, `tool`, `tool.started`, `tool.ended`, `restore.failed`, `snapshot.failed`, `notice`, `answered`, `file.changed`, `file.read`, `file.predicted`, `opened`, `rewound`, and `reconnecting` [event.rs]. Every read skips the events a `rewound` event took back, from its `beforeSeq` up to it; the rows stay in the log. `turn.started` and `turn.ended` are written from the turn's source, the hook, the spinner, or quiet output. Types kagan no longer writes stay in the plugin event list. A live thread appends a user message when `Send` submits a line. It does not append a message from the screen [docs:architecture]. `Interactions` the pending questions; each shows its options [book:cli], and an approval may carry a `detail`: where the code comes from, a folder path, the command or tool title in the agent's own words, the powers and the caution, stored with the question so a restart keeps the card whole.
- **Refused when**: the thread is missing — `not-found` [op/].

### `List`

- **Allowed when**: always [book:cli].
- **Shows**: threads for one project when a project is set, limited, and before a timestamp [book:cli]. `--archived true` lists archived threads; `--archived false` lists threads that are not [book:cli]. An omitted `--archived` returns both [person 2026-10-08]. Hidden threads are included [person 2026-10-08]. `--project` is a hidden alias of `--project-id` [book:cli].

### `Run`

- **Allowed when**: the project exists and the program resolves on the login `PATH`, or in the folder its installer puts it in by default under the home folder (`opencode` in `~/.opencode/bin`, `agy`, `grok` and `goose` in `~/.local/bin`, `amp` in `~/.amp/bin`; `PROGRAM_INSTALL_FOLDERS`) [op/].
- **Changes**: starts a thread in the chosen environment [op/]. The environment defaults to `worktree` [op/]. `--link` is how the thread reaches its program: `terminal` (the default) runs it in a pty, and `acp` starts it as a chat, with no pty: the agent's ACP connection, or `pi --mode rpc` for `pi`, which needs no adapter or Node beyond Pi itself. An `acp` link is refused for a program with no known chat command, and for one whose command's program is not on the `PATH` (`CHAT_COMMANDS`: `opencode acp`, `kimi acp`, `agy acp`, `pi --mode rpc`, and, for `claude` and `codex`, npm adapters with compiled-in floors `@agentclientprotocol/claude-agent-acp@0.119.0` (`>=0.119.0 <1.0.0`) and `@agentclientprotocol/codex-acp@2.10.0` (`>=2.10.0 <3.0.0`), never prereleases). Kagan resolves an npm adapter at launch without waiting on the network: a `claude-agent-acp` or `codex-acp` binary on the `PATH` starts directly; else a managed cached version under `<dataDir>/adapters/<stem>/versions/<version>/` with its executable bin starts directly; else it runs `npx -y <package>@<version>` with the recorded `current` version when it is at or above the floor and not `broken`, else `lkg` when it is at or above the floor, else the compiled-in floor. State lives at `<dataDir>/adapters/<stem>/state.json` with `current`, `lkg`, `broken`, `checked_at_ms` and `integrity`. A successful ACP handshake records the active version as `lkg`; a failed spawn or handshake of an upgraded version other than `lkg` or the floor adds it to `broken` and reverts `current` to `lkg`, or the floor when none was recorded. At most once per 24 hours a background check reads `https://registry.npmjs.org/<package>` (skipped when `KG_OFFLINE` is set), accepts only the highest non-prerelease, non-deprecated version in range that is not broken and has a `dist.integrity` holding an 88-character base64 SHA-512 SRI digest ending in `==` and an HTTPS `dist.tarball` on `registry.npmjs.org` (default port, no userinfo) under `/<package>/-/`. It installs that version into a `.staging-*` folder under `<dataDir>/adapters/<stem>/versions/` with `npm install --ignore-scripts --no-audit --no-fund --prefix ...` when `npm` is on the `PATH`, checks the adapter executable exists, moves it to `<dataDir>/adapters/<stem>/versions/<version>/` (a concurrent install that already published it counts as ready), and only then writes `current`, `integrity` and `checked_at_ms` to `state.json` atomically; without `npm` it pins the version for `npx`. `integrity` records the registry's SRI digest as audit metadata and is not compared with the installed files. A `pi` line that already sets an output mode or a session (`--mode`, `-p`, `--print`, `--export`, `@file`, `--session`, `--session-id`, `--continue`, `--resume`, `--fork`, `--no-session`) is refused with `this line picks its own mode or session, so it runs only as a terminal thread`; the line's other arguments are kept. A `pi` chat gets `--skill`, `--append-system-prompt` and `--session-id` like a terminal Pi thread, and `provider` stays the line. The adapter agents still need their own program: the thread's line is resolved first, and the adapter's `npx` after it when no direct binary or managed cache is used, so a `claude` chat needs `claude`, and Node unless a direct adapter binary or managed cache is present. When starting a `claude` chat with `CLAUDE_CODE_EXECUTABLE` unset, kagan passes the resolved `claude` binary via `CLAUDE_CODE_EXECUTABLE` if its `--version` meets the adapter's `minimumClaudeCodeVersion` (default `2.1.327`), so models added to the local CLI appear without waiting for a new adapter release. Startup is watched for progress rather than a fixed 30-second cliff: the child's stdout or stderr bytes and each completed handshake phase reset a 45-second inactivity budget, with a 120-second hard cap overridable with `KG_AGENT_STARTUP_TIMEOUT_SECS` (clamped to 10 to 600 seconds). If startup takes 10 seconds the thread gets one info notice `Agent is still starting…`. An agent that makes no progress for 45 seconds fails the thread with `the agent stopped responding during startup (45 s without progress)`, one that hits the hard cap fails with `the agent did not finish starting in 120 s`, and its process ends. Both ACP and Pi chats use this watchdog. `project-default` leaves the project folder on its current branch. The status is `starting` [op/]. The stored provider is the full program line [op/]. Without a title, the thread is named by the one saved program whose line it runs, when exactly one has that line; otherwise by the program's short name, such as `Codex` for `/path/codex --fast`, never by the path. Such a thread is not locked, so a rename can still set its title. Parent, quiet, lifecycle owner, visibility, and metadata are set here [docs:plugin-api]. `--quiet` keeps the parent from being told about this thread at all: no child message and no typed line. The host starts that program in the thread's folder, in that thread's terminal, and keeps it running whether or not a window is open. When agent integration is on, the host adds the note and the program flags; the note tells a helper to keep this thread's folder with `--environment reuse:$KG_ENVIRONMENT_ID`, to send its prompt with `kg thread send`, or with `kg thread paste --file` in a terminal thread, and that a child's end reaches a chat parent as a `[kagan]` message. Kimi, OpenCode, and a program kagan does not recognize stay at the `KG_*` variables and `PATH`. An `acp` thread gets the same files, skills and rule for the agent its line names, even when it starts that agent through an adapter, and every ACP session is offered `kg mcp --thread <id>` as an MCP server. A session that opens for the first time starts on the model, the effort, and any non-risky mode the person last used with that agent, from the newest `options` event among that agent's threads; a risky mode is not carried and starts at the agent's own default. A `claude` chat's session also carries `Task` and `Agent` in `_meta.claudeCode.options.disallowedTools`, appends the note to its system prompt, and offers the composed skills as a local plugin in `_meta.claudeCode.options.plugins`, so a chat gets the skills a terminal line names with `--plugin-dir`. A `kimi` or `agy` chat gets no skills from kagan: its session has no skills folder, and an adapter's launch command takes no flags. Opening the app starts that program again when the thread was still running. `--option <id=value>` sets one of the agent's own options, such as its model or its effort, before its first message, and may repeat; the run waits for the session's options, so the first prompt cannot race the choice. An option or value the agent does not offer ends the thread in `error` with a `failed` event that names what the agent offers, and the run returns `invalid`. An agent may announce its own catalog before its configured providers' one, as OpenCode does, so a value missing from the first list gets 5 more seconds for a later catalog that carries it. Only a chat thread takes options: a terminal thread names them in its program line. A run from outside the window that names a mode that asks nothing waits for the person's approval, as choosing that mode does. A run may carry one first prompt: `--prompt`, or `--prompt-file` for a path (`-` for stdin) [book:cli]. On a chat thread it is sent after the session's options, so it cannot race the choice; it arrives as the thread's first user message and opens its first turn once the session opens. Only a chat thread takes a prompt. `project-on:checkout:<branch>` checks out that local branch in the project folder before the thread starts, and `project-on:new:<base>` creates a branch there from that local branch; the new name is the thread title, the same way a worktree branch is named. A worktree's base may be a chosen local branch, and the folder is created from that branch's commit. A worktree whose base commit holds `.kagan/setup` runs it only when the window has the person's answer for that script's content: the window shows the script (its first 200 lines and 256 KiB of characters, and says when the rest is not shown), Run runs it, Skip starts the folder without it and the thread says so, and a start no window answered fails with a message naming the window. A worktree branch name git already answers to — a branch, tag, other ref or revision — gets the next free suffix, `-2` and on. Checking out the branch already current does not move HEAD.
- **Shows**: the new thread [book:cli].
- **Refused when**: `--option` on a terminal run, or one option named twice — `invalid`. A prompt on a terminal run — `a prompt needs a chat thread; run with --link acp` — `invalid`. `--prompt` with `--prompt-file`, an empty prompt, or one over 1 MiB — `invalid`. An empty program — `program is empty` — `invalid` [op/]. An unfinished quote — `program has an unfinished quote` — `invalid` [op/]. A missing program — `program <name> was not found` — `invalid` [op/]. A program that cannot start — `failed` with the reason; the thread is left in `error` with a `failed` event. A worktree on Personal — `git worktrees need a standard project` — `invalid` [op/]. A branch change on anything but a standard project — `Changing branches needs a standard project.` — `invalid`. A create or switch while the checkout has uncommitted changes — `Commit or stash the uncommitted changes in this checkout to create or switch branches.` — `invalid`. While HEAD is detached — `HEAD is detached. Check out a branch here before creating or switching branches.` — `invalid`. With no commit yet — `Create the first commit in this checkout to create or switch branches.` — `invalid`. During a rebase — `Finish or abort the rebase before changing branches.` — `invalid`. During a cherry-pick — `Finish or abort the cherry-pick before changing branches.` — `invalid`. During a revert — `Finish or abort the revert before changing branches.` — `invalid`. During a merge with conflicts — `Resolve the conflicts and finish or abort the merge before changing branches.` — `invalid`. During a merge otherwise — `Finish or abort the merge before changing branches.` — `invalid`. A branch that is not local, including the base of a new branch — `branch <name> is not in this repository` — `invalid`. A new name that already exists — `branch <name> already exists` — `invalid`. A name git would refuse — `branch name <name> is not allowed` — `invalid`. Another unarchived thread in that folder — `Another thread is using this folder.` — `invalid`. A blocked checkout is reported before another thread in that folder.
- **Worktree git for `agy`**: starting an `agy acp` chat thread in a linked worktree passes `--add-dir` for the shared git dir, so git commands reach the metadata outside the folder; a plain checkout, a folder outside git, a `--add-dir` the person already passed for that path, or any other agent adds nothing. A `.git` file that is a link, or whose target is not a genuine repository dir, mounts nothing, as does a shared dir with no back-reference to the folder in its `worktrees`.
- **Waiting on a child**: the agent note and the `kg-threads` skill tell a chat agent to end its turn to wait for a child thread, never to use built-in wait timers/schedules, which would hold the ACP turn in `Working...`.

### `Stop`

- **Allowed when**: the thread exists, including one that is archived [book:cli]. On an archived thread it ends the run now instead of waiting for the archive grace.
- **Changes**: a thread that is still starting becomes idle. A running thread is marked `stopping`; once its program has ended, it records `stopped` and `idle` and becomes idle, with no attention. An ACP thread's connection is dropped, so the agent and what it started end at once, and `stopped` and `idle` are recorded at once, with `turn.ended` `interrupted` when a turn was open, unless the person quit: then the next open writes that turn's end and closes the calls it left open; Stop does not ask the agent to cancel. A turn ends when the program's own hook says so, when its spinner goes plain, when a known agent with no hook shows no change in its visible text for 15 seconds, when a hook-run turn is silent for 120 seconds, or when the program ends. Stopping during an open turn records `turn.ended` with `interrupted` beside `stopped` and `idle`. The program and what it started end at once, including a descendant that called `setsid` while its parent was still alive, except a process that detached after its parent exited; on Windows the program's Job Object ends what it started, except a process started before the program joined the job; where no job could be made, only the program ends. It does not ask.
- **Shows**: the thread leaves the running status [book:window].
- **Refused when**: a missing thread — `not-found` [op/].

### `Cancel`

- **Allowed when**: the thread's link is `acp` and a turn is open.
- **Changes**: asks the agent to end its reply with `session/cancel`, or `abort` for a Pi chat, and returns at once. A permission request the agent is waiting on is withdrawn at the same moment, so the card goes without waiting for the agent's response, and the agent is answered `cancelled`. The agent keeps running, and the turn ends when its prompt's response arrives, or to Pi's `agent_settled` with `aborted`, which is what records `turn.ended`. It does not end the program: use `Stop` for that.
- **Shows**: done.
- **Refused when**: a terminal thread — `this is a terminal thread; stop it instead` — `invalid`. No open turn — `the agent is not answering` — `invalid`. A missing thread — `not-found` [op/].

### `Option`

- **Allowed when**: the thread's link is `acp` and the agent is running.
- **Changes**: chooses one of the agent's own modes or options, such as `mode`, `model` or `thought_level`, from the values it offered, and asks the agent with `session/set_mode` for a mode the answer listed in `modes`, and with `session/set_config_option` for every option it gave in `configOptions`, a mode among them. A Pi chat offers `model` (`<provider>/<id>`) and, when Pi offers another level than `off`, `thought_level`; `model` switches with `set_model` and re-reads `get_available_thinking_levels` and `get_state`, and `thought_level` switches with `set_thinking_level`. A `pi` line that names `--model` or `--models` pins `model`, and one that names `--thinking` or a `:level` suffix pins `thought_level`; a pinned option is not carried to a new chat or re-applied on Start again, and switching inside the chat lasts for that session only. The agent's answer is waited for, so a refusal is the person's to see; the recorded `options` event then holds the choice, and the agent's own `current_mode_update`, `config_option_update` or `thinking_level_changed` is a new `options` event with the full set. Choosing the value the session already holds sends no set call and returns done. It does not touch the transcript.
- **Shows**: done.
- **Refused when**: the agent is not running — `the agent is not running` — `failed`. An option the agent did not offer, or a value it did not offer for that option — `invalid`. A missing thread — `not-found` [op/].

### `commands` event

- **Writes**: the agent's own `available_commands_update` becomes a `commands` event holding every command whole: its name, its description, and the hint of an unstructured input. A Pi chat's `get_commands` answer becomes one in the same shape, without hints. A later event replaces the list, and a restart replays the last one, so the box's `/` list survives a restart without a second store. An update that repeats the list the log already holds writes nothing. A command that names no input has no hint.

### `Run` on a Pi chat

- **Changes**: a Pi chat runs `pi --mode rpc` with the line's arguments, kagan's `--skill` and `--append-system-prompt` flags, and `--session-id` when the thread has a stored conversation; a chat whose first start passes no `--session-id` stores the id Pi names, and Start again resumes that session when Pi reports messages in it, or starts a new one with an info notice. The session's model and thinking level come from Pi's `get_state`, `get_available_models` and `get_available_thinking_levels`; a Pi with no usable model still opens and writes an error notice. Pi's own retries and compaction appear as notices, and an extension dialog is answered `cancelled` with a warning notice because chats cannot answer Pi extension dialogs yet. Tool calls run without approval questions because Pi asks none.

### `StartAgain`

- **Allowed when**: the thread exists, is not archived, its program is not running, and its folder is ready.
- **Changes**: runs the thread's program again in the same thread and folder, at the size the window last gave it. A `claude` thread resumes its conversation with `--resume` and the id kagan gave it at the first start with `--session-id`. When the thread has no id, or Claude Code has no conversation with it, the agent starts a new conversation with a new id and the thread gets an info notice. A `codex` line with no arguments resumes with `codex resume <id>`: the thread's saved id, or else the one Codex conversation that began in the thread's folder since its last start, which kagan then saves. None, two, or a line with other arguments start a new conversation with an info notice. An `opencode` thread gets an id at its first start with `--session ses_<id>`, which creates the session when it is new, and Start again passes that same id; OpenCode 2.x refuses a session id without the prefix, so kagan adds it when the saved id does not start with it. A `pi` thread gets `--session-id` the same way. A `kimi` line with no arguments resumes with `--session session_<id>` when Kimi Code has one session for this folder since the last start under `KIMI_CODE_HOME` or `~/.kimi-code`. For `codex` and `kimi`, that one file is saved on the thread while the program is running. A later file does not replace a saved id whose file is still there. An id another thread already holds is left alone, and two files before one was saved start a new conversation. When the saved file is gone, the next file that run writes replaces the id. None or two, before one was saved, start a new conversation with an info notice. A line that already picks its conversation (for `codex`, one that names `resume` or `fork`; for `opencode`, `--session`, `-s`, `--continue`, or `-c`; for `pi`, `--session`, `--session-id`, `--continue`, `-c`, `--resume`, `-r`, `--fork`, or `--no-session`; for `kimi`, `--session`, `-S`, `--continue`, or `-c`), and every line with agent integration off, gets nothing added and no notice. Opening the app does this for a thread that was still running: active or starting, or idle because quit stopped it. An `acp` thread asks the agent to load the conversation the thread stored, when its `initialize` answer says it can load one: the agent replays it, kagan keeps the transcript it already has, and nothing is written twice. An agent that cannot load, or that refuses this conversation, starts a new session with an info notice, which holds the agent's own words when it refused. When the agent comes back with another value for an option the thread recorded, kagan asks for the recorded one again, and an info notice `Mode restored: <name>` says so when that option is the mode. A thread the person stopped, one that exited, and an archived thread stay as they are. A thread left stopping because the person asked it to stop is marked failed and is not started again.
- **Shows**: the thread, now `starting` or `active` [op/].
- **Refused when**: a running thread — `the program is still running` — `invalid`. An archived thread — `restore the thread before starting it again` — `invalid`. A folder that is not ready — `invalid` [op/].

- **New thread here… (not an op)**: on a terminal thread it sits on the ended line under the terminal, and on a chat in the prompt bar's More menu; shown for an ended thread that is not archived, whose folder is still there, belongs to its project and is ready (the same test core applies when it runs there). It opens the new-thread screen with the thread's folder as the only choice, shown as one line with the folder's name, and its full path in a tooltip, under a title that names the thread. Start runs `ThreadOp::Run` with `environment: reuse:<environment id>` and the program the person picks. Cancel and Escape return to the ended thread.

- **Copy thread ID (not an op)**: the thread menu on a row, the title bar's thread menu, and `CopyThreadId` in the command list (⇧⌘C on macOS, Ctrl+Shift+C elsewhere) write the thread's id (`thr_…`) to the clipboard and show the window's `Copied` toast. The row's menu copies the id of the row it was opened on, whatever thread is shown. The command list row is greyed with `Open a thread first.` when no thread is shown. Nothing reaches the engine: the window already holds the record, and `kg thread get` prints the same id.

### `Input`, `Paste`, `Send`, `Report`, `Resize`, `Scroll`, `Select`, `Copy`, `Screen`

- **Allowed when**: the thread's program is running in the host. On an ACP thread, `Input` is the prompt: it records the user `message`, opens the turn, and sends `session/prompt`. One prompt runs at a time, and `Send` is the same call: while the turn runs, both hold the text as a waiting message instead of sending it. An `Input` may carry files in its JSON `attachments` (the CLI has no flag for it), and a terminal `Input` that carries one is `invalid` rather than dropping it. Every `@` word in a chat prompt that names a file or a folder inside the thread folder goes to the agent as its own `resource_link` block beside the text, with the `file://` URI of what it names, the file's name and the folder-relative path as its `title`, and one folder marked by its trailing `/`; a quoted `@"a b.md"` names a path with spaces, and a path with `..`, an absolute path, a word that names nothing there, or a `@thread:<id>`/`@project:<id>` kagan has no record of stays plain text. `@thread:<id>` and `@project:<id>` name a thread or a project instead: the block's `uri` is `kg://thread/<id>` or `kg://project/<id>` and its `description` is the `kg` command that reads it (`kg thread events <id> --json`, `kg project get <id> --json`), because the agent has no other way to open one. A mention ends at whitespace, and a comma or a full stop after it is not part of the name. A bare `thr_...` id in the words names a thread the same way, bounded by whitespace or `([{"'` punctuation. A thread reference the composer carries as a structured pill arrives as one `mention` attachment of kind `thread` with the live title and a `kg://thread/<id>` URI, merged with the ids the words name, so `@thread:thr_x` and a bare `thr_x` never send twice. On the wire the agent receives each referenced thread twice: a `resource_link` block and a `Referenced threads:` text block naming the title, the id and the `kg thread events <id> --json` read; the stored user `message` keeps the person's text with only the `mention` attachments, so the transcript draws clickable pills that jump to the thread and a deleted thread reads as a muted chip. The recorded user `message` carries one `attachment` of kind `file` for each file, and of kind `mention` with its own kind (`folder`, `thread`, `project`) for the rest, so the transcript can draw what went with the words. A whole prompt with a mentioned file is at most the 1 MiB text cap; nothing else changes. Every other op here is refused without `--terminal`, because an ACP thread has no pty; `--terminal N` still reaches an extra terminal.
- **Changes**: `Input` writes text to the program's terminal and brings the view back to the bottom. `Paste` does the same, wrapped in bracketed-paste markers when the program asked for them; otherwise its newlines become carriage returns. A paste that names a path is `invalid` and sends nothing; `kg` reads `--file`, or stdin when the path is `-`, up to 1 MiB, and sends the text. Escape and the other control characters are removed from pasted text, so it cannot end a bracketed paste or type a command. `Send` types text the same way, then presses Enter, as one write, up to 1 MiB. It takes the text or `--file` (`-` for stdin), like `Paste`; `kg` reads the file and sends the text [book:cli]. It can run while the program is busy and appends to input already on the line. Without bracketed paste, embedded newlines become carriage returns inside that write. Empty text and text that is only control characters are `invalid`. A program that has ended, and a write that fails, are refused and write no `message`. The typed text is a user `message` only after the write succeeds. A plugin's `threads.send` or `chat.send` stamps that user `message` with `origin: { kind: "plugin", pluginId, userGesture: false }` from the host, never from plugin arguments; so does the first prompt of a plugin's `threads.spawn`, and a queued message keeps its origin across a restart. It does not queue on a terminal thread; a chat holds it in the thread's queue. Input the writer has not yet handed to the program's pty counts against a 4 MiB budget for that program, and the budget comes back as the writer hands bytes over. Replies to the program's own queries, such as a cursor position, are never counted or refused. `Report` sends mouse-report bytes (decimal values, 0 to 255) to the program without that scroll reset, so a scrolled view stays where it is. `Resize` sets the program's size, from 2 to 1000 columns and 1 to 500 rows. The last client to resize sets it. `Scroll` moves the view by lines into the history, up when positive. Each program keeps 10,000 lines of history and at most 2,000,000 cells across them, so a terminal 1,000 columns wide keeps 2,000 lines and a window that grows wider trims the oldest lines to stay inside the budget, including while a full-screen program holds the alternate screen. `Select` starts a selection at a cell (`simple`, `word`, `line` or `block`), or moves the end of the one there is (`extend`). `Screen` changes nothing.
- **Shows**: `Screen` returns the visible rows as an ANSI redraw, with the modes that change what keys send. With `--scrollback` it returns every kept line as plain text. `--lines` is refused without `--scrollback`; with it, the count is from 1 to 10000 and the result is that many last rows of the same text, or the whole text when there are fewer. A plugin's `threads.output` is that scrollback plain text, newest 256 KiB. `Copy` returns the selected text, or nothing when no text is selected; a whole line copied has no newline at its end. `Input`, `Paste`, `Send`, `Report`, `Resize`, `Scroll` and `Select` return done, except an ACP `Input` or `Send` that waited: that returns text naming its number, how many messages wait, and the `kg thread steer` call that sends it now; a delivered message returns done, so the text starts with `Queued as` only when the message waits. `WorkspaceEvent::Screen` follows a change, at most about 30 times a second.
- **Refused when**: the thread has no running program — `not-found` [op/], and an ACP thread's agent that has ended — `invalid`, saying the agent is not running and to start the thread again. A `Send` that still carries a path — `send the text, not a path` — `invalid` [op/]. Input, paste or send to an archived thread — `invalid`, `this thread is archived; restore it to type`. A size outside those limits — `invalid` [op/]. `Input` text or `Report` bytes over 1 MiB — `invalid` [op/]. A write that would take the budget past 4 MiB — `full`; it writes nothing and leaves the view where it was. `--lines` without `--scrollback`, or a count outside 1 to 10000 — `invalid` [op/]. A settled screen is kept across a restart, at most 4 MiB for the whole snapshot. A crash while the program is still running leaves the reason and no screen. The thread says no output was saved for that run. An ended program whose screen was kept still answers `Screen` and `threads.output`.

### `Queue`, `Unqueue`, `EditQueued`, `Steer`

- **Allowed when**: a chat thread, one whose link is ACP. A terminal thread refuses all four — `this is a terminal thread, not a chat; only a chat holds queued messages` [op/].
- **Changes**: a chat thread holds the messages the person sent while its reply ran, oldest first, up to 32, in the `queued_messages` table: closing kagan keeps them, with the files and any plugin origin they carry, and the next open shows the same rows over the box, under the word `Queued`, and sends them in the same order. `Steer` sends one now: the message it names, or its text with any files it carries, goes first in the queue and the running turn is cancelled with `session/cancel`, so that message is the next prompt and the transcript stays. With no turn open it joins the rows still draining at the front and sends when a session drains it, so a stopped thread says it sends next and waits for Start; with nothing draining it is an ordinary send, and one that is refused puts the row back where it was. `Unqueue` removes a message, so it is never sent; `EditQueued` replaces its text and keeps its files, and the new text is what sends. When a turn ends, the oldest waiting message is sent once, automatically, and opens the next turn; an agent that starts again sends what still waited. A drain asked for while a turn still runs takes nothing, so a session that opens or a turn end that arrives late leaves the order alone; the running turn's end sends the oldest. A row leaves the queue, and the store, before its prompt goes, so a crash in between loses that message rather than sending it twice. Each change emits `WorkspaceEvent::Queue(thread)`.
- **Shows**: `Queue` returns `Queued`, the waiting rows in the order they send, each with its number, its text and its files, and `kg` prints it as JSON, compact with `--json`. `Unqueue` and `EditQueued` return done. `Steer` returns text when it steered, and done when no turn ran and it sent instead. A person's `Send` or `Input` that waited returns text naming its number.
- **Refused when**: a missing thread — `not-found` [op/]. A number no waiting message holds — `not-found` [op/]. A 33rd message — `failed`, naming the 32 it holds. `Steer` with neither text nor `--message`, or with both, an empty text with no files, or a text over 1 MiB — `invalid` [op/]. Empty text for `EditQueued` while the row carries no file — `invalid`. An `Input` with more than 10 files, or a file over 35 MiB — `invalid`, naming the file.

### `EditSent`, `Continue`

- **Allowed when**: a chat thread, not archived, on an ACP link. `EditSent` needs a sent `Role::User` message seq in the visible transcript. `Continue` without `--after`, or after the last reply, needs the reply ended and no message sending.
- **Changes**: `EditSent` asks the person when it comes from the socket. It holds the queue, stops the agent, writes a `rewound` event from that message's seq, and sends the new text with the message's files. Where the agent announced a fork point before that message it opens the agent's own fork; otherwise it opens a fresh ACP session in the same folder, clearing the stale session id and points, and seeds that session with a bounded summary of the visible turns before `seq` on the wire only, followed by the rewind note naming the files the removed replies changed, while the stored user message keeps only the edited text. Waiting messages send after its reply. The folder is not changed, options are kept, and held messages resume. `Continue` starts a new chat thread in the same project and folder (even after the source thread moved to another project, via `Prepared::Inherit`), with the source's agent and options. Its log holds a copy of the source's visible conversation up to the end of that reply and a notice naming the source, with a fresh-session line when no fork point exists. Its agent opens the agent's own fork where one exists; otherwise its first fresh session is seeded with the copied history before the user's next prompt on the wire only, while the stored prompt stays clean. The original thread is untouched.
- **Shows**: `EditSent` done once the fork or fresh session is open and the new prompt is sent. `Continue` the new thread at once, while its fork or fresh session opens.
- **Refused when**: a missing thread or seq, or a seq that is not a visible person's message — `not-found` [op/]. An edit already starting, a message being sent, or a reply still running for `Continue` — `invalid`. The person declines — `invalid`, `declined: …`. The agent refuses or times out the fork — `failed`, and nothing changed: the transcript and conversation stay, and a running agent reopens its session. A `Continue` thread whose fork fails stays, failed, with the reason as a notice. Start again opens the fork again, never a new session, except a fallback thread whose fresh session opens new again.

### `Terminal` (`New`, `List`, `Close`)

- **Allowed when**: the thread exists. `New` also needs it not archived and its folder ready.
- **Changes**: `New` starts the login shell in the thread's folder with the thread's `KG_*` variables and gives it the next number; numbers are not reused while the thread lives. `Close` ends that shell and what it started: its process group and parent-linked descendants on macOS and Linux, except a process that called `setsid` after its parent exited, and its Job Object on Windows, except a process started before the shell joined the job; where no job could be made, only the shell ends. A shell that exits closes itself. Archive ends a thread's extra terminals when its 10-second grace ends, whether or not the program still runs; Undo within the grace keeps them. Delete and Quit end them at once. None is restored after a restart, and none writes an event or changes the thread's status or marks.
- **Shows**: `New` returns the new terminal; `List` returns each open one with its number and the title its shell set. The terminal Ops above reach one with `--terminal <n>`.
- **Refused when**: a missing thread, or a number that is not open — `not-found` [op/]. `New` on an archived thread or a folder that is not ready — `invalid`. A shell that cannot start — `failed`.

### New thread in the window

- A `Run as` control sits in the screen's fold, under the sentence it stands for, when the chosen line names an agent kagan can start over ACP (`claude`, `codex`, `agy`, `kimi`, `opencode`): two segments, Terminal and Chat. Any other program has only a terminal, the control is not drawn, and the sentence says `Terminal`. The screen's default is Chat, and the choice is sent with `ThreadOp::Run` as `--link`; the screen forgets it the next time it opens. With Chat chosen the screen also says `This agent answers in the thread’s transcript. You type prompts here; there is no terminal.` A `claude` or `codex` chat starts its npm adapter: a user-installed adapter binary or managed cache runs directly, otherwise it needs Node and its first start downloads the package; without either the start is refused.
- A click on a program seal selects it and starts nothing: the ember ring and the ink name move to that seal, the keyboard goes to the row of seals, and the sentence's `Chat` or `Terminal` follows the program it names. Enter on the row or in the search picks the seal under the keyboard and closes the list without starting; Start starts the chosen program; Space on the row selects the seal under the keyboard, and a second click selects the same seal again. The `+N` circle opens a card of every program over the page, and its `Custom command…` entry opens the program line fields; opening the card dismisses an open branch menu, so two cards never stack.
- The screen opens on the thread's name field (its placeholder `Name this thread (optional)`), and Enter there starts the thread when Start is on, the same as Enter on the form or on the chosen seal: the field is the form's first focus, so the key the actions at the foot advertise must work on it without a Tab.
- `New thread` while the plugin ask is open closes the ask and opens the plain form, so the shortcut always reaches the form the ask stands in for.

### Terminal in the window

- The page header's quiet slot beside the title names the project and where the thread runs: `repo · project folder`, `repo · <personal folder>`, or `repo · worktree feat/x` for a worktree, whose branch is said once; a chat says its branch only under its box, so the header names the project alone there. The slot keeps its 240-point cap, so it never takes the title's room, and the whole folder path stays in Details.
- The wheel and trackpad scroll the history. Shift+PageUp and Shift+PageDown page it. Output that arrives while the view is scrolled up does not move it; typing does.
- Drag selects, double-click selects a word, and triple-click selects a line. The selection is drawn in the theme's selection color. Releasing the mouse copies that text. `terminal-copy-on-select` is on when unset, and saved `false` leaves the clipboard alone. A selection that ends empty, such as a plain click, copies nothing. A release that copied says `Copied` in the window's toast and clears the selection, so nothing looks selected after the copy.
- Copy is Cmd+C, or Ctrl+Shift+C off macOS; it copies, says `Copied` and clears the selection even while `terminal-copy-on-select` is off, because the person asked for it. Paste is Cmd+V, or Ctrl+Shift+V off macOS. `kg thread copy` also clears the selection it takes.
- A program that asks for mouse reports (DECSET 1000, 1002 or 1003) gets clicks, drags and the wheel. It gets them in the SGR form when it asks for 1006, and in the legacy form otherwise. Shift overrides this: the press selects and the wheel scrolls in the window. A release reported to the program copies nothing. Shift-drag is this window's selection and copies.
- Terminal from the drawer's Add panel menu (`+`) opens an extra terminal as a tab of that sidebar, selects it and gives it the keys. Cmd+T does the same and opens the sidebar when it is hidden. The center shows only the program's terminal. Shift+Cmd+] and Shift+Cmd+[ step the keys through the program's terminal and each extra terminal. × on a tab, or Cmd+Shift+W in an extra terminal, closes it, and the keys go to the selected tab, or the Add panel control, or the close when no panel door is drawn. A terminal opened with `kg` adds a tab and does not change the selected one. Showing another thread shows its terminals.
- Browser from the drawer's Add panel menu (`+`) opens the Browser tab and gives its address field the keys. Only http and https open, from the field and for links inside the page, and a bare name such as `example.com` gets https, or http for a local host such as `localhost:3000`. The page appears on the first address and is hidden whenever its tab is not drawn. Closing the tab drops that thread's view and clears the address, while showing another thread hides the page and keeps each thread's own tabs and address, so a thread's Browser tab comes back with it. The profile persists inside the data folder, so cookies and logins survive tab closes and restarts; the toolbar's Clear browser data wipes them. The page never gets the camera or microphone. On Linux the page is WebKitGTK. When `DISPLAY` is set and `GDK_BACKEND` allows x11 (unset, `x11`, or `*`), including the stock `wayland,x11,*` fallback list, the window uses X11 so the page can sit in it; on XWayland an inherited `GDK_SCALE` above 1 is ignored and `KG_SCALE` sets the X11 UI scale. A Wayland-only `GDK_BACKEND` (no `x11` or `*`, such as `GDK_BACKEND=wayland`) keeps the window Wayland-native and the page says so. The address field says `Enter URL…`; with no page the tab shows the shared Empty state, `No page open.` over `Type an address and press Enter.`. The address row has Back, Forward, Reload, Clear browser data, and Open in external browser; below 340 points of drawer width the last two fold into a More browser actions menu. Back, Forward and Reload stay off until a page is open. Open in external browser opens that address in the system browser and stays off until the address is a web address. An https address shows a lock. While a thread drives the page, the address field stays hidden and those four controls stay on the row with Driven by, while Take back page sits at the end of the URL line under it and the tab strip stays above so the person can see tabs the agent opened. A plugin with the browser area drives this same page through `kagan/browser`, with the same verbs as `kg browser`, and it does not add a second Browser tab. Each thread has its own browser session and its own tabs: a thread's agent drives its own page with `kg browser`, the tab then shows `Driven by <thread>` with the URL and Take back page on the line under it instead of the address field, and showing another thread hides the page without ending the browser session. Another thread's Browser tab is its own session with its own tabs and pages, never a held message or conflict. Archiving or deleting a thread drops its browser session. Hidden pages of background threads without an agent are capped at four across threads, closing the least recently used background session's open pages beyond that while keeping its tabs and addresses; an agent-driven session keeps its pages until its 30 idle minutes end. The page is hidden in the same step that takes its tab, panel, overlay or thread away, and it is shown again by the next frame. Take back page, or `kg browser close`, leaves the page as the person's with its address in the field.
- Cmd-click, or Ctrl-click off macOS, on an http or https link opens it in the system browser and does nothing else: no selection and no mouse report. A link the program set with OSC 8 opens its target; other links are read from the text, across wrapped rows.
- A clicked web link in a chat opens in the Browser tab while `chat-links-browser` is on, and in the system browser when it is off; an unset `chat-links-browser` counts as on. It selects the tab that already holds the same URL (reopening its page when it has none), loads into the active tab while that tab is blank, and otherwise opens a new tab, reusing the active tab once 16 tabs are open. A `mailto:` link opens in the system browser, and a blocked scheme opens nothing. A `file://` link in a chat or thought opens its local path in the Preview tab and expands the right sidebar when Preview can show it (an image, Markdown, CSV/TSV or UTF-8 text), ignoring any `#L…` line fragment and decoding percent-encoded characters such as spaces; a folder, missing file or file Preview cannot show goes to the system's default app instead. Right-clicking a `file://` link opens a menu with Open in Preview when Preview can show the file, Open with Default App, Reveal in Finder on macOS or Show in Explorer on Windows or Show in File Manager on Linux, and Copy Path.
- When the thread's terminals printed a local link (localhost, 127.0.0.1, 0.0.0.0, [::1] or [::]), the row over the terminal shows Open host:port at its right end for the newest one. The button, Cmd+Alt+O or `kg window open-local-link` opens it.

- A terminal thread that ended draws one line under the terminal, on the page's ground and in the terminal's ink: the cause, which an exit states in full (`Exited with code 1.`) beside the steps and which the whole line repeats in its tooltip; Start again as the filled step; New thread here… when the folder can be reused; and `…`, whose menu holds Save diagnostics when the program failed, was interrupted, or its screen was not kept in full. A clean stop or an exit 0 keeps no `…`.

### Chat in the window

- A thread whose link is `acp` opens as a chat instead of a terminal. It opens on the newest page of its log, 200 events, and the page above joins as the person scrolls to the top, with the reading position kept on the row they were on; a thread the window has shown keeps its folded transcript and its pages while the thread lives, so showing it again reads and folds nothing twice. A page begins at the first event of the turn it holds part of when that turn fits in one bounded read (1,000 events), so the rows it draws keep their shape when the page above joins; a longer turn keeps a mid-turn page, and the pages above bring the rest; a page that cannot be read says so under the box, and the next reach of the top or a second open of the thread asks again. The transcript is the thread's events, folded into one row per thing: a person's or agent's `message` and the agent's `thought` each read as one block per message id and kind, even when another stream's chunks arrive in between, so a message or a thought an agent runs in parallel is never drawn twice, and a message and a thought never join each other even when the agent gives them one id; a chunk that names no message joins the row of its kind already in hand, never one the turn before wrote; each is drawn as markdown, with a single line break drawn as a line break rather than CommonMark's space, and a `notice` reads as one plain line. A `tool` is one row per call id, each event carrying only what the agent said that time; the row keeps the kind, the title, the input, the output, the diff and the locations, and its start and end are the `at` of the first and last event for that id. A `plan` is not a row: it is the card over the box, and a `usage` is beside the row under the box. Each row is a named part (`message`, `thought`, `work`, `bundle`, `turn`, `notice`); a permission request is not a row: its card takes the prompt box's place. A message draws no name and time row: a person's message is a bubble on the right, at most 80% of the column, and the agent's is plain markdown in a 640 point measure inside the column, so a line reads at about 95 characters while a fenced block or a table takes the whole column. `h1` and `h2` are 15 semibold, `h3` 13 semibold, `h4` to `h6` 13 medium, the body is 13 over a 20 point line, and a heading has 16 points above it and 8 below, so a heading never outranks the page title. At either row's end, while the pointer is on it or its row has the keyboard, the time and Copy sit on a chip that takes no height, so a message keeps the transcript's 8 pt gap under it: when the centre gives the column 760 points the chip sits in the free space right of the prose, bottom-aligned with the last line, and a person's bubble takes it at its left; when it does not, and after a block that fills the column, the chip overlays the words' end on a `bg` pill whose left edge fades 16 points. A message is one Tab stop, a named label, and the copy is in it; the box's stops reach the transcript newest first, walking backwards from the box, and the pointer path is hover. Enter or Space on a focused message copies its words, so the Copy never needs the pointer. The keyboard's ring frames an agent's whole message — its prose, a fenced block or table, and the time and Copy in the margin — on the row's eight-point padding; a person's frames only the bubble and the chip at its left, on the same padding, and both are drawn over the box so focusing moves nothing. The longest line of either wraps inside its own box, so a long word, inline code or URL never paints past the bubble or the column, and a short message keeps its own width instead of filling the 80%. The accessible name stays `<who>, <time>` and the value is the text. When a turn starts, its work, the agent's thoughts and its tool calls alike, folds into a group row: while the turn runs the row says `Working · 6 steps`, with the step in hand beside it (`Running command  cargo t`), the busy mark in its leading slot, and how long the turn has taken (`28 s`), counting every second it runs, and the steps stay hidden until the person opens the row, which keeps that choice as more steps arrive. A message the agent sends ends the group above it, which reads its run's end and stays above the message, and the work after the message opens a new group below it, so the rows stay in time order and the newest work is the last row; a message stays outside every group and is always in view. When the turn ends its last group's row becomes `Worked for 12 s · 6 steps`, in the expansion it had; a failed turn says `Worked for 12 s · failed` and is drawn open while it is the last row, and an interrupted turn says `Worked for 12 s · stopped`; a turn with no work at all draws no group row. A group says `Working` only while its thread can still answer, so a turn whose thread stopped before its own end event, because kagan quit, reads `Worked for 12 s · stopped` with no busy mark instead of a spinner that never stops, and the turn after it settles that group the same way. A message or a notice ends the run of work before it, so that group stops saying `Working` and reads `Worked for 12 s · 6 steps` from the turn's start to the message; the work after it opens a group of its own below the message, and a chunk that names a message joins the row that id opened, wherever it sits, and never reopens or moves its group; a chunk that names none joins the row of its kind in hand — the newest group's last thought, or the agent message that is the last row — so once a new group has opened it joins that new one, never the closed group above the message. A thought's first chunk reaches the log at once, so the transcript shows it while it streams, and the chunks behind it batch in memory and reach the log as immutable rows every 1.5 s, every 4 KB, or on the next event of another kind, and a file edit's diff keeps three lines of context around what changed instead of the whole file. Only the turn's end settles the last group; an earlier group keeps its run's end. Running and done read as one group, and the fold stays the first step's row; a turn's first group spans the turn from its start, a group after a message starts at its own first step, and each ends at the turn's end or at the message that ended its run, not at the first and last step's.
- A `prototype` fenced block in a message draws one frame where the fence sits, the message's width and 360 points tall at the theme's radius and one-point border, with the page scrolling inside and a 24-point bar over it holding `Open in Preview` and `Show source`; both are Tab stops and Enter runs the one with the keyboard. The page is inert: a document kagan builds puts the CSP meta first in its head (`default-src 'none'; script-src 'none'; style-src 'unsafe-inline'; img-src data:; font-src data:; base-uri 'none'; form-action 'none'; frame-src 'none'; object-src 'none'`), the live theme's page tokens as `:root` properties, and no base; a fence that is a page of its own keeps its doctype, head and body, with kagan's head entries placed just after its doctype or first `<html>` tag, where the parser reads them first in its head and an HTML comment cannot swallow them, while a fragment sits in the body of the document kagan builds. The view denies every navigation except the one load of its own document, which it recognises as `about:blank` on WebKit and as that same document's `data:` URL on WebView2, every window, download and file dialog is denied, and it has no bridge, so the page has no origin, no network and no storage. A fence over 64 KB stays as mono text under one muted sentence saying why, and Show source draws the fence text under the frame and hides it again. `Open in Preview` shows the same page in the Preview tab, which fills the panel under its header until Escape or Close. One window holds three frames: a fourth drops the oldest, hidden before it is removed, and a frame whose row leaves the transcript is hidden until it is drawn again. A fence with another info string, or one still streaming without its closing line, stays a code block. The bundled `kg-prototype` skill teaches the fence and the page tokens.
- A row is one line of 28 points, with 8 points under it at the top level and 6 under a step inside a group: one leading slot of 16, a label, the title in the terminal face for most kinds and `muted_foreground`, an optional badge, and the outcome at the right, or the time it has taken once the call has started, always with its unit (`28 s`), which counts every second it runs and stops when the call ends. The slot holds the kind's icon, and a waiting, running or failed row puts that state's mark there instead, the clock, the spinner or the failed mark, so no row shows two icons; the chevron that opens the body takes the same slot while the pointer is on the row, or while the body is open, so the row is calm at rest and its words start on the transcript's own left edge. A waiting row has no outcome yet and shows no time, because the wait is not the run. The label has the agent's tense, `Waiting to read file` before the agent starts it, `Reading file` while it runs and `Read file` when it is done, and a row whose own title already opens with that verb drops the drawn label, so it reads `Read src/app.css` and not `Read file  Read src/app.css`; the kind stays in the row's name and in the icon's tooltip. An edit, a delete and a move name the file from the thread's folder (`src/app.css`), and the tooltip carries the whole path the agent sent. A diff draws one 28 point header per file, the folder in muted type and the name in semibold with a Copy for the path, and the patch under it holds only its hunks, because the header already says which file they are; Open in review is a small ghost link with a chevron at its right, sized to its words. A waiting row says its state in the label alone, `Waiting to …`, and has no word at its right end; a running row carries `busy` and a failed row `failed` in the row's right-hand slot, at the end of the line, never after the command, so `busy` is not read as an argument, and its label is in that token, so nothing is read by colour alone; `Running` starts at `InProgress`, because ACP's `pending` means the call has not started. A tool's name is cut where it would fill the row, at 28 characters in the label and 14 in the badge, because the label keeps its whole width against the fixed right-hand slot and the title is the one part that gives way: a name the agent makes long never pushes the state's word or the time past the row's edge, where they would be cut with no ellipsis at all. A title is one line, and a command's newlines read as single spaces, because a line break in the title would draw over the rows around it; the title is cut on a word to the room the row has left after the points it sits in, its label and its right-hand slot, measured at the row's last paint, so the row's own edge never halves the last word, and the tooltip carries the whole title, or the whole MCP or tool name its label cut. Expanding shows the thought as markdown, the arguments as `key: value` lines, the command in a bordered mono block of its own above its output in the terminal colors, the diff with added and removed in the review's colors, or the skill's name and an Open skill button. A block of output is mono 12, inset 8 across and 4 up and down, at the theme's radius, filled with the terminal's own ground and, where that ground is the page's own fill, edged in `line`, and it is only as tall as its lines until it reaches 240 points, where it scrolls on its own; it reads the text without the markdown fence an agent may have wrapped it in, as do the Read row's line count, the running command's last three lines and the row's `exit <code>`, and it carries Copy for the text it shows, on hover. The agent's words are kept: kagan names a row's kind and never relabels what the agent said.- Consecutive finished looking rows (read, search, fetch) fold into one bundle, `Explored 3 files, searched 1 time`, which opens to the rows inside; a row that finishes later folds into the bundle it follows. Editing, commands, MCP calls, skill loads and failures never fold, so what changed the folder stays visible. A tool call whose name is `mcp__<server>__<tool>`, or `kagan_<tool>` for kagan's own server, reads `Called <server>.<tool>`, and one that loads a skill reads `Loaded skill <name>`; a call the agent leaves no kind for is named by the tool's own name, `Used execute`, with `a tool` only for the call whose agent gives no name at all, and a title that only repeats that name is dropped; anything else keeps its ACP title.- Only the last row opens by itself, and only while it has something live to show: a running turn's group does not, because its steps are its body and it shows the step in hand on its own line, and a command never does either, showing its last three lines under the row instead, while a failure that ends the turn stays open. The person's own expand or collapse wins, for as long as the thread is shown. While the agent works and nothing live is last, one `Working…` row with the busy mark ends the transcript, and a live group is always the last row and carries its own mark, so two working marks never show at once; a permission the thread waits on stops it, because the card is the one thing to do. Those spans come from the events' own times, and a live one counts on to the workspace clock every second without an event until its step or turn ends, so a running row's time always matches the run it names.
- The transcript's scroll area fills the center panel, while its rows keep the one 760 point column, centred, with the same left and right edges as the prompt box below it. The scroll bar is the kit's own, at the panel's far right, and the rows' 16 px inset keeps it off the words. A meridian runs down the transcript's right margin once the person has sent three or more messages: one hairline 24 points in from the panel's edge and 8 points clear of the kit's thumb, in the `line` token at rest and `ink` while the meridian has the keyboard. Each of the person's messages is a 6 point filled diamond at its row's share of the transcript; ticks closer than 8 points merge into one, whose name and tooltip say `N messages`, so the line holds at most one mark per 8 points however long the thread. A single tick's name and tooltip are the message's first line. The message in view is an 8 point `ink` bar across the line that follows the scroll. A tick's band is 24 points wide and 8 tall. Hovering the margin's aim band for 150 ms draws the ledger beside the line, centred on the hovered point: one card in the `popover` fill, a 1-point `border` and the theme's radius, a `Filter messages` field on top, then one list oldest first of every message, an 11 px mono time column, a filled diamond for the person and a hollow one for the agent, and the first line of each message at 13 px, the person's in `ink` and the agent's in `muted`; the row in view fills `raised` and the list opens on it, and more rows than fit scroll. The card keeps the height it opened with, so a query that narrows its list never moves the filter field. The card's top follows the point and is clamped between the transcript's 8-point insets, so a point low on the line draws it low and a point high draws it high, and a keyboard opening draws it at the message in view's place. Typing narrows the list. Up and Down move the keyboard's row, Enter or a click reads that message in the transcript, and Escape closes back to the meridian. A press on the rail opens the ledger at that place and pins it open until Escape, Tab, a press outside it, or a row pick; a pin keeps its place while the pointer moves along the rail, while a hover is a peek that follows the rail and closes 250 ms after the pointer leaves both the rail and the card, so crossing from a tick into the card never closes it. The meridian is one Tab stop named `Messages in this thread`; Enter or Down opens the ledger on its field, and Opt+Up and Opt+Down step between the person's prompts from the transcript without opening it [418, which supersedes 317's marks].
- The transcript follows its tail while the person is at the bottom; scrolling up stops that and shows Jump to latest, the transcript's own named button on the Tab path, which returns to the tail; the row the transcript's top cuts fades into the ground, as the bottom already does. While a question waits it keeps one quiet muted line, `Waiting for answer <question>`; the person's answer replaces it with one `Answered <question> — <answer>` line, a cancelled question leaves neither, and an answered permission leaves no such line.
- A permission request the agent sends is a card where the prompt box was, and not a row: what it wants in one sentence, the command or path in mono, `It runs in this thread's worktree.` when a command or an edit has one, and, when the agent offers `Always allow`, one muted line saying what that grant covers: `Always allow stops this agent asking before this kind of call.`; then the agent's own options as buttons, in the order Deny, Always allow, Allow once, with the agent's labels kept and Allow once filled. It does not take the keyboard from the draft, and a popover it replaces hands that keyboard back to the draft. The same pending interaction is listed in the Questions pane, and answering in either place answers both, and only the person can answer; a chat thread on screen does not open that pane when its permission arrives, because the card is already the one thing to do, while a question docks its card in the same place. A question that is still open when the agent's turn ends goes with the turn. A question from `kg thread ask` docks in the same place: a `Question` header with an attention dot and a chevron that collapses it, the question in semibold body ink, one radio row per option with its label, its muted one-line description when the asker gave one and its number key 1-9 at the right, then an `Other…` row whose field takes typed text, and Cancel and Submit answer at the foot. Submit is off until a choice is made, and while Other has no text, and one muted line says which; a long question or description wraps and the body scrolls at 320 points rather than cutting. An option id `other` or `cancel` is refused, because the Other row and the card's Cancel own them. The card takes the box's place and the keyboard: digits 1 to 9 pick, Up and Down move the pick, Enter submits, also from the Other field, Escape collapses it to its header and keeps its place, so a second Escape leaves it collapsed, and Tab walks the card, the Other field, Cancel and Submit. Cancel answers `cancel`, the asking command is told, and the thread stops needing the person. A thread that is not on screen shows the same card in Questions, with the thread's title above it as a link that shows that thread, and the command or path it asks for in mono under the title; answering it there answers the asker too; a question whose chat is on screen neither opens nor selects that pane, which lists only a question whose thread is not on screen and the permissions of every thread. The card and a list over the box, a picker or the model popover never show together.
- The chat is the transcript and one prompt box, in one centered column: the box holds the text area and its hint, `Ask <agent>…`, whose keys are in Send's tooltip (`Send (Enter). Shift+Enter adds a line.`, and while the agent answers `Send (Enter) waits for the reply to end. Cmd+Enter steers it now.`, with Ctrl+Enter off macOS), and the bar under it. The bar holds the plugin prompt buttons, the quiet ways on, and the action where Send sits: Send while the agent waits; while it answers, Send beside the round stop button, which moves its fill more than a message written now waits for the reply to end or is steered into it; a disabled `Stopping…` while a stop is on its way; and Start again once it has stopped. Send is one round button at the bar's height, filled with the theme's `action` while it can send, and a 1-point `line` ring with its arrow in the disabled ink while it cannot, and it is off while the box is empty, the agent is not running, or a send is in flight, and it shows its loading state while the send is on its way. The text, its placeholder and the first chip share one left inset, and the round Send's right edge mirrors it; the top and bottom insets are one step, and the bar sits one step under the line, so the box starts as one line and grows to six before its own area scrolls. While the agent is not running the text area is read-only: it keeps the draft and takes no typing, and its hint is `<agent> stopped (exit 0).` or the reason a start failed, with `Start it again to send.` after it (`Claude Code stopped (exit 1). Start it again to send.`), or `<agent> is not running.` when no run recorded an end, or `This thread is archived` in an archived thread, so the box never looks ready to send a prompt it would refuse; a draft hides the hint, and the end line is then the box's one note, a Need. One note under the draft states at most one thing in one of three tones: a Hint in `muted` (`Type a prompt or add a file.`, or a picked command's hint), a Need in `needs` (the line that says how the run ended, that the thread is archived, or a file it refused), or a real failure in `failed`; the first keystroke clears the Hint or the failure. Under the box one quiet row states only what it has: the project chip first, then the branch a worktree thread writes on, and the context gauge `<used> / <size>`, whose tooltip and name say `<used> of <size> tokens in context`; a personal thread with no reading yet draws the chip alone. The empty transcript's one line says `<agent> is ready in <branch or folder>.`, or `Starting <agent>…` while it starts. While this thread waits on a permission the card takes the box's place and the call above it keeps saying `Waiting to run command`: the box is not drawn, its draft stays, and the answer or the question leaving puts the box back with the draft and its focus; the card lists the option that grants nothing first and does not take the keyboard from the draft, and when more than one waits it shows the oldest with `· 1 of N` in its title. A thread's draft stays with it: showing another thread and coming back brings the text back, with the caret after it, and each thread keeps its own, until the person sends it, clears the box, or deletes the thread, which drops its draft and its files. Selected text draws in the accent, readable in both modes; a block of terminal colors selects in a 28% wash of the terminal's own foreground, because the accent does and keeps the output's colours their own, and a notice's or a thought's muted words take a step toward the ink so they still read at 4.5:1 while selected. Letting go of the mouse with words selected copies them and the window's `Copied` toast says so, while `terminal-copy-on-select` is on; that switch covers the terminal and the transcript, and the release copies wherever it lands, even past the transcript onto the strip under them. The prompt box does not copy on release; Cmd/Ctrl+C copies its selection silently. A drag across the transcript selects the words of its messages, thoughts, notices and tool output, across rows, and letting go copies them as plain text, a command before its output: a message's markdown and a block's code arrive without their markup. A row's own line, its arguments and its plan steps are not words of the transcript and are never selected. A copy made from a selection in the center chat, the transcript's words or a page's, gives the keyboard back to the box, so typing and Enter continue the draft. A markdown view the window draws, such as Preview, Skills or a plugin's page, copies its selection the same way: `Copied` lands in the window's toast, unless an Undo is waiting, wherever in the window the words were Cmd+C, or Ctrl+C off macOS, copies the box's own words or a transcript selection, or the review's shown patch, and says the same word; a page's text view takes its own chord and copies without a word, so the page says `Copied` from the chord only when the page, not its text view, holds the keyboard. A copy clears the highlight it took, on any of them, so nothing looks selected after a copy; the box's caret stays after the words it copied, so typing continues the draft.- The `+` opens one menu: `Attach files`, then a muted line naming the limit, `Up to 10 files, 35 MB each`. The item opens the system file dialog for many files; a paste of an image or of files from the clipboard, and a drop on the box, attach the same way. A file that is a folder, cannot be read, or is over 35 MB is refused with its own line in the box, and so is a file past the tenth, so the files already there stay. Each file waiting in the box is one card above the bar: an image is its own thumbnail, a video a tile of the same size with a play mark and its name and size along its bottom edge, and any other file a name and size card with a `File` mark, and each card carries an `x` (Remove <name>). A message may be files alone, with no text. Sending closes the cards with the draft; a waiting message keeps its files, `Edit` keeps them, and the next open shows them again. The transcript draws a sent message's files above its words: an image is its thumbnail, a video its play tile, anything else its mark, name and size, each card opens the file in the Preview panel from the copy kagan keeps under `<data>/attachments/<thread>`, and its name and tooltip carry its place when a message holds more than one file, so two files of one name are two cards to `kg ui` and to a screen reader. Over ACP an image is a `ContentBlock::Image` only when the agent advertises `promptCapabilities.image`; otherwise kagan sends nothing and says which file the agent cannot take. A file up to 1 MiB whose bytes are UTF-8, without control characters other than newline, carriage return and tab, is an embedded text resource when the agent advertises `embeddedContext`, and every other file is a `ResourceLink` to the copy, which every agent takes. Before the session opens, a prompt with files is refused with `the agent is still starting; try again in a moment`, because nothing yet says what the agent takes; a text prompt still sends. A terminal thread has no prompt box, so it has no `+` and takes no files.
- The box's bar begins with `+` (Add files), then the agent's mode as a control of its own, then one chip for its model and effort, then the action. The mode stays a control of its own because a mode that lets the agent act without asking must stay visible: it draws the group's icon, the agent's word for the value in force (`Auto`) and a caret, is named `Mode: Auto`, and opens only the mode's menu. The one chip draws the group's icon, the model in the ink and, after it, the effort in muted ink, behind one caret (`Opus 5.5 High`), and is named `Model: Opus 5.5, Effort: High`; a bar whose agent offers no model names its first other group's value in that place. One click opens one popover above the chip with every group the agent offers as its own section: a `Search models` field at the top filters the model list by name or description, the model group follows under its own name with one row per value, the agent's description and a check on the one in force, inside a 240-point cap that scrolls, and the count under the field (`9 of 9`, or `3 of 9` once a query narrows it) is drawn whether or not there is a query, and the list keeps the height it opened with through a query, so typing never moves the field. A row with a description is taller than a bare one, so the fade follows the rows the list actually cuts rather than a count of values, and only the edge that cuts fades: a scrolled list shows it at the top and a list with more rows below shows it at the bottom, and the list comes to rest one row past the row a down step lands on and one row before the row an up step lands on, so the row a person lands on is never the dimmed one, and a row's tooltip and hint carry the whole model name and its description, which the row cuts to its width. A query that matches nothing says `No models match.` under the model's name; a row's right inset keeps its check clear of the scroll bar. The list opens on the model in force, so the check the chip names is on screen. The effort follows as one row of pills with the value in force filled; every group of exactly two values, one off and one on (`off`/`on`, `false`/`true`, `disabled`/`enabled`, matched on a value's id or name in any case), is a row with the group's icon, its name and a switch; and any other group is its own titled section of pills. A section is separated by the space above its title rather than by a rule. No group ever draws a chip of its own. The field has the keyboard on open and `Up`/`Down` move the model highlight and bring it onto the screen with the edge past it fading; when the agent offers no model there is no field, and the first `Tab` reaches the first pill. A query puts the cursor on its first match and the list comes with it, `Enter` takes it, `Tab` moves between the field, the pills and the switches, and `Esc` closes the popover and gives the keyboard back to the draft. The card is as wide as the centre chat's column when that is narrower than 480 points, and it is clamped to that column, so it never covers the sidebar beside it; the column is read every frame the card is open, so a sidebar that opens under the card narrows it too, and a paint that finds the column moved asks for the frame that redraws the card. A window that draws two chats at once has no single column to follow, and there the card keeps its 480 points. The model and the effort are found by ACP's category first and the id after, so an agent that keeps a nonstandard id still gets the list and the muted effort. The mode keeps its own width when the bar is narrow and the model chip is long, so the mode's word is never cut to `..`; a mode word wider than its 220-point ceiling, which ACP does not bound, truncates with an ellipsis there and keeps its whole self in its name and its tooltip. Typing never reaches the thread. Choosing a model sends `ThreadOp::Option` and closes the popover; choosing a pill or a switch sends it and leaves the popover open, so several groups change in one visit. A refused change names the group and the value it refused (`Could not change Model to Opus 5.5`), so the person is not left guessing which pick failed. A chip is drawn only while the agent runs and the group has a value in force, and the model chip only when the agent offers a group beyond the mode, so a stopped or archived chat has no chip, and a permission's card takes the box's place, and the controls with it, while an approval is open. A mode whose id or name says it asks nothing, such as `Bypass permissions`, `Full access` or `YOLO`, is drawn in the warning colour and with a warning mark in its chip and in its menu, so nothing is read by colour alone, and choosing it asks once, naming it and what it allows, and Cancel sends nothing; a mode drawn as a switch asks the same way before it turns on.
- Over the box, in the same column, the messages waiting for the reply to end stand as one row each, 28 points high, in the order they send: a `CornerDownRight` mark, the message cut to one line with its whole text in the tooltip, then Steer now, Edit and Delete. A row with files and no text shows their names in place of the text, and a row with both names its file count in the tooltip. Steer now sends that message first and cancels the reply, because ACP cannot add to a turn that already runs; its tooltip says so. Edit replaces the row with a box holding its text, Save and Cancel, and Enter saves; the files stay with it, and an empty save is allowed only while a file is there; Delete removes the row and the message is never sent. The rows stand under the cards and nearest the box, so `chat-queue-<n>` reads as part of the box. Enter in the prompt box sends while the agent waits and waits while it answers; Cmd+Enter steers the draft.
- Thread references ride above the box as one removable 24 pt pill per thread with its live title: `@` offers this project's threads first and a pick replaces the `@query` token instead of inserting text, pasting a `thr_...` id for a thread that exists pills it instead of pasting text, Backspace at caret `0..0` pops the last pill, and each pill's remove control takes the keyboard. The composer's context row under the box carries the project chip beside the branch: the disambiguated project name with its whole name and path in the tooltip, opening the same searchable card with its check and `+ Add project`, and it is off in an archived thread. The model popover lists every installed ACP provider: the current provider's live models first, then the other providers each under their own agent-mark header with a `Handoff` caption, searchable by provider, model name or description; a provider that never ran yet offers one `Default model` row. Picking another provider's model enters handoff mode: the source thread pills itself at the box's head, an empty box is seeded with `Continue from `, the chip reads `<Provider> · <Model>`, a quiet `Handoff to new thread` bar with a dismiss control sits at the top of the box, and Send becomes `+ New thread`, even on a stopped thread. The dismiss control, removing the source pill, or picking the current provider's model ends it, clearing the seeded prefix when the box still holds only it. `+ New thread` starts a top-level sibling thread in the same project and environment with the picked model option, sends the prompt with the source thread as a mention, clears the old composer, and shows the new thread; a failed start keeps the handoff, the prompt and the pills, and says why.
- The box's two lists open over it, in the composer's column 8 points above the box, in the option overlay's frame: as wide as the box, at most 360 high, the theme's border and popover fill, an 8-point inset that every row and the count line share, and one 32-point row per line drawn, the pick filled with `raised` and a row other than the pick lit on hover. The list is a lazy uniform list whose own height is its rows up to the cap, so a long list scrolls and the pick always stays inside the card. Rows are grouped with one muted header (`Commands`, `Threads`, `Projects`, `Folders`, `Files`), each with its own mark: `/` takes the agent's commands, one row per command with `/name` in medium ink, the agent's description muted and cut to one line, and the agent's input hint at the row's right end. `@` takes the things a prompt can name, in that order: this project's threads with the child threads first and a `child thread` badge that takes the window's fill on the picked row, the project's name muted beside each; every project; the folders the thread's files sit in; then the files. A file row is its bare path, filtered on the path; the quotes belong to the token it inserts. The row names are `chat-command-row-<name>`, `chat-thread-row-<id>`, `chat-project-row-<id>`, `chat-folder-row-<path>` and `chat-file-row-<path>`. The token the caret is in is the query — a command matches on its letters in order and on its description, everything else on any part of its name — and works in the box, which keeps the keyboard: Up and Down move the pick and scroll it into view, Enter or Tab picks it, Escape closes the list and keeps the draft until the token changes, and a click picks its row and leaves the keyboard in the box. Picking replaces the token's whole word, read again at the pick so a caret that moved mid-word leaves no tail, with `/name `, `@path `, `@path/ ` or `@thread:<id> `/`@project:<id> `, with the caret after it; a path with a space is written `@"a b path"`. A picked command's input hint becomes the box's hint, and one 12 px muted line under the draft repeats it while the draft leads with `/<name>`. A row keeps its whole label, detail and hint in a tooltip, and the hint line keeps its own in one, because both cut to a line. A command's hint is cut at 160 points when the agent's text is longer, so it never takes the name's room. The count line says how much of the list shows: `N of M` while a query is set, and `<N> commands, <K> shown` (or `<N> mentions, <K> shown` for `@`) when the whole list is longer than the card. A list with nothing in it says why: `This agent offers no commands.` for a command list the agent never sent, or `No command matches.`/`No file matches.` while a query leaves nothing, and Enter then belongs to the box. A file list draws one muted line under its groups about the folder it reads: `Reading files…` while it reads, and `No files git lists here.` for a folder git lists nothing in. An `@path` a chat prompt sends is also a chip in the person's message: a 24-point pill filled with the window's `bg`, with the mark of what it names (a file, a folder, a thread or a project) and its name in 11 px, cut with an ellipsis at 280 points, its whole name in its tooltip and `<Kind> <name>` as its accessible name.
- The list is the agent's own: kagan's skills reach a chat as tools, never as commands the agent did not advertise, so `/` lists exactly what its `available_commands_update` sent.
- Over the box, in the same column, stack one-line cards: the child threads that are running, with their count, and the agent's plan, with how many steps are done. Each opens on a click, Enter or Space into its list, and starts collapsed, and a child thread in that list opens on a click, Enter or Space into the center.
- A plugin may draw the transcript body, and only the body: the prompt box and its bar, the waiting messages and the cards over it, the strip, focus, Send, Cancel, Start again and every approval stay kagan's. The person picks it in Settings → Plugins → Replace parts, or with `kg plugin use chat <id>`, and Cmd+Alt+N takes it back. Its reads are the log's own events, ascending by default, 100 a call and 200 at most. A plugin command with `"prompt": true` draws as a small ghost button in the prompt bar, before the action, at most four in the window, and runs for the shown thread; with an `icon` it is icon-only and keeps its `title` as the accessible name, and its `description`, when it has one, is the button's tooltip, so a click says what it does to the draft before it is made, and the tooltip opens beside the button, inside the chat pane and away from the draft. A command with `"kind": "toggle"` draws a host switch on its button, reports `on` or `off` in its value for `kg ui`, and takes its per-thread or global state and dynamic title from the plugin's `setCommandState` and `setCommandTitle` calls; the two commands a plugin pins in the page header before the `…` button use the same host toggle and title. A button the bar cannot hold at its full width ellipsizes its label rather than pushing the action out of the box. A command that writes the draft replaces one undoable edit, so the undo key puts the person's text back.
- While the agent answers, the bar's action is Cancel, a round stop button, with Send beside it: Cancel ends the reply and keeps the agent, and it takes back the permission card that agent raised; a question it asked the person through kagan stays. Escape, or the Cancel button, does that. A running thread's thread menu starts with `Stop agent` for a chat and `Stop` for a terminal, showing the `StopThread` key; it ends the thread and its agent, and the row is absent once the thread is not running.
- Escape acts on the chat the keyboard is in, not on the thread the center shows: the chat's own view answers `CancelTurn` for its thread and lets the key go when it has no reply to cancel, so it reaches the page behind it and closes it as before.
- The strip over the transcript is the one a terminal thread draws. A chat does not draw the ended line: once the agent stops, the box says how in its one Need note — `<agent> stopped (exit 0).`, the reason a start failed, or `<agent> ended when kagan quit.` — and Start again takes Send's place in its bar. Beside it sits one icon button, More, whose menu holds the quiet ways on: New thread here… when the thread's folder can be reused, and Save diagnostics when the run that ended left a reason to report. A stopped chat with neither draws no More button. An archived chat says `This thread is archived.` and offers neither button, because Start refuses an archived thread. New thread here… opens the new-thread screen as it does for a terminal thread.
- A message row's context menu (right-click, Shift+F10, or the Menu key) holds `Copy`, and on a non-archived ACP thread, `Edit and rerun…` on a person's message and `Continue in a new thread` on an agent reply; items that do not apply are absent, never disabled, and the same Edit/Continue actions also appear on hover beside `Copy`.
- `Edit and rerun…` replaces the bubble with an inline editor holding the message's text and its files as read-only chips; `Edit and rerun` asks for confirmation naming how many replies leave the thread and how many waiting messages send after it, with Cancel holding the keyboard. On confirmation the edited message sends and the transcript reloads past the `rewound` event; a failure keeps the editor with the reason.
- `Continue in a new thread` opens the new thread at once with its prompt box focused; its transcript is the copied conversation with the shared-folder notice, and its spinner runs while the agent's fork or fresh session opens.

### `Archive`
- **Allowed when**: the thread exists [book:cli]. Allowed in every status, including a thread that is already archived [person 2026-10-08].
- **Changes**: the history stays; the run stops after 10 seconds; unarchive in that window cancels the stop [book:threads]. The window's Undo toast lives as long as that grace, and keeps its time while the pointer or the keyboard is on it; Escape closes it and returns the keyboard. The row leaves the sidebar once the store write and the waiting-interaction delete finish; the thread's agent files and a worktree's retirement run after it, and the thread on screen leaves as quickly as any other because the archive goes out before the next thread's read mark. The thread leaves the sidebar [CONTEXT]. Archiving a thread archives the threads nested under it in the sidebar and its lifecycle dependents, transitively [CONTEXT]. A managed environment starts a 10 second retirement when it has no unarchived thread left [book:threads]. The Op never asks [person 2026-10-08]. The window asks before archiving a thread whose visible, unarchived threads nested under it will leave, at any depth and even under a hidden or archived thread: one line `Also archives N child threads.`, a second `Its screen will not come back.` while the thread is a terminal thread, and Archive (the default, on Enter) and Cancel (Escape), and the Tab key reaches a `Don’t ask again` box that draws its own focus ring; ticking it saves `confirm-archive` `false`, and the Settings switch `Ask before archiving` saves it back to `true`. A thread with no unarchived child threads archives with no dialog, and so does `kg thread archive`.
- **Shows**: the thread is listed on Archived [book:threads]. The window asks first only for a thread with visible, unarchived threads nested under it that will leave, and only while `confirm-archive` is not `false` [person 2026-10-08]. A dialog left open archives nothing; its Cancel leaves the thread shown.
- **Refused when**: a missing thread — `not-found` [op/].

### `Unarchive`

- **Allowed when**: the thread exists. A live thread is already unarchived; the call returns done and writes no event.
- **Changes**: brings an archived thread back [book:threads]. Inside the 10 second grace, the stop does not happen [book:threads]. Reuse of its environment clears retirement [docs:architecture]. It does not ask.
- **Shows**: the thread can return to the sidebar.
- **Refused when**: a missing thread — `not-found` [op/]. The lifecycle owner is still archived — `invalid`, message `unarchive the lifecycle owner first`.

### `Delete`

- **Allowed when**: a person approves [docs:architecture].
- **Changes**: removes the thread and its history for good, and the threads that name it as lifecycle owner [CONTEXT]. Declining removes nothing [docs:architecture].
- **Shows**: a pending interaction on the thread named for the approval, or a standalone question when the command names no thread [docs:architecture] [book:cli]. The question shows its options. It names the thread, and when the delete would destroy a personal folder it names the folder and its contents; it always names the refusal: uncommitted work refuses the delete until the worktree is removed again.
- **Refused when**: the person declines — `failed` [book:plugins] [op/]. An agent cannot answer it. A missing thread — `not-found` [op/]. A worktree whose removal was refused — `invalid`. The thread stays until Remove again.

### `DeleteArchived`

- **Allowed when**: something is archived, and a person approves the one question.
- **Changes**: deletes every archived thread and its history for good in one commit, with each thread's lifecycle dependents, so a thread is not taken twice; the threads nested under it in the sidebar stay [CONTEXT]. A thread whose worktree removal was refused stays archived with its tree while the rest go, and the answer names how many stayed; only a set with nothing deletable is refused outright. It then rewrites the file with one `VACUUM`, so the pages the deletes freed go back to the file system, which needs about the file's own size in free disk; the answer names the threads, the bytes of history and the new file size, or says the disk was too short and the file stays as it is. Personal folders the delete would destroy are named in the question before it is asked, and removed only after the approval; a folder two of the archived threads share is named too, and the one commit removes it once. With nothing archived it asks nothing and answers `No archived threads.` A restore or an archive while the question waits withdraws it, and the question is asked again with the set it now names; a set that emptied answers `No archived threads.`.
- **Shows**: a standalone question naming the set, the number of archived threads, the bytes of their history and each personal folder it destroys with what is in it, with Cancel and Delete. A tree that stays archived for a refused worktree is named too. The window draws `Freeing space…` on the Archived page while the threads go and the file is rewritten.
- **Refused when**: the person declines — `invalid`, `declined: …` [op/]. An agent cannot answer it. A personal folder that changed after the question — `invalid`, `a folder changed while you decided; delete again`, and nothing is deleted. A worktree whose removal was refused — `invalid`, and nothing is deleted when no archived thread is deletable; otherwise the refused trees stay archived and the rest go.

### `DeleteArchivedMany`

- **Allowed when**: one of the named threads is still archived, and a person approves the one question.
- **Changes**: deletes the named archived threads and their history for good in one commit, with each named thread's archived lifecycle dependents, so a tree is never taken apart; threads its question did not name are left alone, and a named tree whose worktree removal was refused stays archived with its tree while the rest go, named in the question and the answer. It then rewrites the file with one `VACUUM`, like `DeleteArchived`. With nothing of the set still archived it asks nothing and answers `No archived threads.`
- **Shows**: a standalone question naming the set the way `DeleteArchived` names its set, with the number of named archived threads, the bytes of their history and each personal folder it destroys with what is in it, with Cancel and Delete. A tree that stays archived for a refused worktree is named too. The window draws `Freeing space…` on the Archived page while the threads go and the file is rewritten.
- **Refused when**: the person declines — `invalid`, `declined: …` [op/]. An agent cannot answer it. A personal folder that changed after the question — `invalid`, `a folder changed while you decided; delete again`, and nothing is deleted. A worktree whose removal was refused — `invalid`, and nothing is deleted when no named thread is deletable; otherwise the refused trees stay archived and the rest go.

### `SetPinned`

- **Allowed when**: the thread exists [book:cli].
- **Changes**: pins it to the top of the sidebar, or unpins it [CONTEXT] [book:cli].
- **Refused when**: a missing thread — `not-found` [op/].

### `Notify`

- **Allowed when**: the thread exists [book:cli].
- **Changes**: sets the thread's own notification level: `default` follows the global `notify`, `all` and `asks` replace it with that level, and `muted` posts nothing for this thread. A muted thread shows a muted mark beside its title and in its sidebar row. It writes no event.
- **Refused when**: a missing thread — `not-found` [op/].

### `Rename`

- **Allowed when**: the thread exists, including one that is archived [book:cli].
- **Changes**: a rename in the window stores the trimmed title, with bidi marks and control characters removed [book:cli]. A title may be at most 200 characters, the same cap a saved prompt has; a new thread's title has it too. A rename from the socket stores it once; a later one leaves the locked title as it is [record.rs]. The program, the environment, and the branch stay. It writes no event.
- **Shows**: the thread, with that title, when the title changed [book:cli].
- **Refused when**: a blank title — `invalid` [op/]. A title over 200 characters — `invalid`, naming the cap. A locked title renamed from the socket — `invalid`, and the title stays [record.rs]. A missing thread — `not-found` [op/].

### `Move`

- **Allowed when**: the thread and the target project exist, and they are different [book:cli].
- **Changes**: files the thread under another project, so the sidebar draws it in that project's group at once. A thread moved into a standard project takes that project's folder when its folder is a Personal folder git does not answer to, or a project checkout where either the current folder or the target folder is a git repository: its environment becomes the target project's folder, so Changes and Details read that repo, a program running in the old folder is stopped first so the next turn runs there, and the stored conversation is cleared, so the next StartAgain starts a fresh agent conversation in the target folder while the thread's event log is kept. The old folder stays on disk. Any other move — a Personal folder git already answers to, a non-git project checkout moved to another non-git project, a worktree, or a move into Personal — keeps the record's environment, folder, branch, title, event log, parent and lifecycle links, extra terminals and running program exactly as they were. The environment keeps the project that made it, so removing, restoring or sweeping the folder still uses that project, and the moved thread keeps running in it. Children do not move: each keeps its own project and its parent link. The move itself writes no event; stopping a running program for a folder transfer writes that stop's events.
- **Shows**: the thread, with its new project and, after a folder transfer, its new folder [book:cli].
- **Refused when**: a missing thread, or a missing target project — `not-found` [op/]. The project the thread is already in — `the thread is already in that project` — `invalid`. No thread id, or an id that is not a plain identifier — `invalid` [op/]. The composer's project chip and the thread menu's Move card list every project in sidebar order with a check on the current one and a case-insensitive search; picking the current project closes the card, and `+ Add project` opens the project form.

### `SetParent`

- **Allowed when**: the thread exists and is not archived, and the named parent exists, is not archived, and is in the same project [book:cli].
- **Changes**: attaches the thread under the parent, or with no parent detaches it, so the sidebar draws the nesting at once. Only the record's parent link changes, with no message in either parent's conversation: a child's later turn end is sent to whatever parent the record then names. A detach lands the thread in the nearest section above its former parent, so it stays beside its old siblings instead of jumping to the root list. The lifecycle owner never changes. It writes no event.
- **Shows**: the thread, with its new parent [book:cli].
- **Refused when**: a missing thread, or a missing parent — `not-found` [op/]. An archived thread, or an archived parent — `invalid`. The thread itself as the parent, or the thread nested under one of its own descendants — `invalid`, the cycle is named. A parent in another project — `invalid`, move the thread to that project first. A tree deeper than four — `invalid`, naming the limit. On the command line, a parent id and `--clear` together, or neither — `invalid` [book:cli].

### `MarkRead`

- **Allowed when**: the thread exists [book:cli]. Opening the thread marks it read.
- **Changes**: the thread is no longer unread [CONTEXT]. Its row updates in place instead of reloading the workspace, so opening a thread does not wait on the event log. Attention itself moves on idle, on error, and when a question is raised. It does not append `opened`; that type is no longer written.
- **Refused when**: a missing thread — `not-found` [op/].

### `SetMetadata`

- **Allowed when**: the thread exists and the caller is setting that plugin's own value [docs:plugin-api] [book:cli].
- **Changes**: stores that plugin's metadata on the thread [book:cli]. A tool with scope `tagged` is offered only on threads that carry it [docs:plugin-api].
- **Refused when**: a missing thread — `not-found` [op/].

### `WaitEvent`

- **Allowed when**: the thread exists [book:cli].
- **Shows**: the next event of that kind after `after_seq`, or no event when `timeout_ms` passes [docs:plugin-api] [op/]. The kind is one of the live event types listed under `Events` [event.rs].
- **Refused when**: an unknown kind — `invalid` [op/]. A missing thread — `not-found` [op/]. A timeout is not a refusal [op/].

### `Wait`

- **Allowed when**: the thread exists [book:cli].
- **Shows**: `waiting` after the turn ends, `exited` when the row is idle (a clean exit or Stop), `failed` when the program failed, `not-busy` after two seconds with no open turn, or `timeout` when `timeout_ms` passes [op/]. `not-busy` waits out that arm. A timeout leaves the thread alone.
- **Refused when**: a missing thread — `not-found` [op/].

### `Turn`

- **Allowed when**: the thread exists. A `start` for a program that is not running is ignored.
- **Changes**: `start` opens a turn and records `turn.started`; `end` closes it and records `turn.ended` and `waiting`. A `start` while a turn is open, or an `end` while none is, changes nothing, so a late `end` is harmless. On an ACP thread it changes nothing: the prompt owns that turn.
- **Shows**: nothing. An agent's own hook calls it, so it is hidden from `kg --help`. It sends to a running app and otherwise does nothing: it never starts an app, and it always exits 0.
- **Refused when**: a missing thread — `not-found` [op/].

### `Ask`

- **Allowed when**: the thread exists and is not archived [op/].
- **Changes**: stores a question with that title, those options, and its fields when it declares any, for the person to answer. A field is a `string`, `boolean`, `number`, or `select`; a number answer is a whole number (`i64`). A select carries choices; an optional one also has a None item that answers `null`, and `required: true` drops that item. A second ask while that question is open does not add another [op/].
- **Shows**: the interaction id at once. The person's choice is an `answered` event carrying the title, the option id, and one value per field (empty when no fields were declared) [event.rs]. Questions draws that title and those options from the pending row.
- **Refused when**: an empty title, fewer than two options, a field or choice with an empty id or label, a repeated field id, a repeated choice id, a select with no choice, or a select default that is not one of its choices — `invalid` [op/]. Also `invalid`: more than 32 fields, more than 32 choices in one select, an id over 64 characters, a label over 128, or a placeholder, default, or string answer over 4096 [op/]. Nothing is stored. A missing thread — `not-found` [op/]. An archived thread — `invalid` [op/]. An answer that misses a declared field, names a field the question did not declare, gives a value of the wrong kind, or answers `null` to a required select — `invalid`, and the question stays [op/]. A plugin cannot answer it, and the card stays for the person [docs:plugin-api].


### `Tools`

- **Allowed when**: the thread exists [book:cli].
- **Shows**: the tools offered to that thread, and the plugin instructions [book:cli]. A plugin's standing `instructions` and any `instruct` text for this start go out as MCP server instructions, with kagan's note and the skills list; each tool description still stands alone [docs:plugin-api]. A `claude` thread's note rides on its own system prompt instead, so this leaves it out unless that channel is missing: agent integration off, a subcommand line, or a chat whose agent does not advertise a system prompt. With no plugin host the list is empty. That is the contract before plugins load [docs:architecture] [person 2026-10-08].
- **Refused when**: a missing thread — `not-found` [op/].

### `Files`

- **Shows**: the thread folder's files as paths relative to it, sorted, at most 2000: what `git ls-files --cached --others --exclude-standard` lists, so tracked files and untracked files that git does not ignore. The command runs on the background executor.
- **Refused when**: a missing thread or environment — `not-found`; an environment that is not ready — `failed` [op/]. A folder git cannot list, or one that is not a repository, shows no files rather than an error.

### `CallTool`

- **Allowed when**: the named tool is offered to that thread [book:cli]. Its input is checked against the tool's schema before the plugin runs [docs:plugin-api].
- **Shows**: the tool's text, and whether that reply is an error [book:cli]. A tool or CLI job that runs past 120 seconds fails with an error that names the plugin [docs:plugin-api].
- **Refused when**: an unknown tool, including when no plugin host is installed — `not-found` [docs:architecture] [op/]. A schema miss — `invalid` [docs:plugin-api] [op/]. That empty host is the contract before plugins load [person 2026-10-08].
- **Writes**: `tool.started` before the dispatch and `tool.ended` after it, with one id of kagan's own; `skill_load` is served here and gets both too. `error` for a refusal, a schema miss, a plugin error, or a timeout, `ok` otherwise. A hidden thread gets both rows, and a missing thread neither; neither row holds the input, the reply, an error text or a plugin id.

### `Details`

- **Allowed when**: the thread exists and has a folder.
- **Changes**: nothing. It never fetches, never writes to the repository, and runs no `git status`.
- **Shows**: the folder, the environment kind, the program line, and, in a git folder, the branch (none on a detached HEAD), the base branch with how many commits the branch is ahead of and behind it (none when the repository has no base branch), and the last five commits with short revs, newest first. Outside git, `git` is none and `repos` lists each direct visible repository folder one level down with its branch from the cached worktree list (the entry matching that folder, else the first); no deeper folder is read, and discovery and worktree lists are reused until the folder's direct entries change or 30 seconds pass.
- **Refused when**: a missing thread — `not-found`. A thread with no folder — `invalid` [op/].

### `Links`

- **Allowed when**: the thread exists.
- **Changes**: nothing.
- **Shows**: every http and https link the thread's terminals keep, as plain text, the program's terminal first and then each extra terminal in number order, each link once at the last place it was printed.
- **Refused when**: a missing thread — `not-found` [op/].

### `Search`

- **Allowed when**: always [op/].
- **Shows**: threads whose title, or whose kept terminal lines, hold the text, ignoring case: threads that are not archived first, then archived ones when `--archived` is given, each marked `archived`. An empty text lists every thread, newest first, with no snippet. Hidden threads are left out. Each has its project's name and, when a kept line matched, the last such line, cut around the match, and the lines to scroll back to show it. At most `--limit`, 50 when left out. Kept lines are the running program's scrollback, or the screen kept after it ended; an archived thread's screen is released when its grace ends, so then only its title is searched.
- **Refused when**: text longer than 256 characters, or a limit outside 1 to 200 — `invalid` [op/].

## Automation

An automation is a named text, a program line, a time, and a folder, that starts a thread in one project [CONTEXT]. The time is every N whole minutes (1 to 1440), every day or every weekday at a local clock time, a five-field cron expression in local time, or once at a time. Each run starts a thread with the program line and the agent options it names, then sends the text once the program is running. Naming a mode that asks nothing in an add or an update from outside the window waits for the person's approval. An update that changes a risky automation's text, program, environment, link, or options waits too. A chat run (`--link acp`) sets the options before the first message, as `kg thread run` does. The automations page says each automation as one sentence — `Every weekday at 09:00 · Claude Code in webapp` — with its last runs as up to seven diamonds at its right: filled for a run that ended fine, hatched for one that failed, hollow for the next. Opening one shows its sentence as the page, editable in place, the text it sends under it, and its runs as a timeline; it can pause, resume, run now, edit, delete, and open each run's thread. Deleting an automation (`AutomationOp::Delete { confirmed }`) skips the person question when `confirmed: true` and `requester: None` (after in-app confirmation), while `requester: Some(..)` still asks the person. It does not run while kagan is quit.

### `Add`

- **Allowed when**: the project exists, the name and text are not empty, the program line parses, exactly one time flag is given, the time is valid, a cron expression parses, and options are either empty or on a chat thread whose program speaks ACP [op/].
- **Changes**: saves the automation on that project. An interval is first due one interval after it is saved; a daily or weekday time is first due at its next clock time; a cron expression at its next matching minute; a one-time run is due that many whole minutes from now. A run in a project folder uses `project-default`; a new worktree, a personal folder, a checkout or an existing environment is stored as the environment it names. A run that does not start keeps its reason as `lastError` on the automation, and its row's last run says `Last start failed: <reason>` as its value and tooltip, until a run starts. A due interval whose last three runs in a row all ended in an error does not start a thread: it pauses instead, and the activity log gets one line, `Automation “X” paused: 3 runs failed in a row`.
- **Shows**: the automation [book:cli].
- **Refused when**: an empty name, a name with a control or bidi character (a bidi override or isolate, which reverses the text drawn after it), a name over 120 characters, empty text, text over 1 MiB, an empty program, an unfinished quote, a time flag that is missing or given twice, minutes outside 1 to 1440, a clock time outside 00:00 to 23:59, a cron expression that does not parse, an option that is not `id=value`, options on a terminal thread, or a chat thread whose program does not speak ACP — `invalid` [op/]. A missing project — `not-found` [op/].

### `Update`

- **Allowed when**: the automation exists, and every field the request names passes the same checks as `Add`, with the stored link, program and options checked after the change [op/].
- **Changes**: replaces the name, text, program, link, options or folder it names, and leaves the others. Naming a time replaces the time and moves the next run to it; it does not start a run at once. A changed time keeps a paused automation paused. It clears a failed start's reason.
- **Shows**: the automation [book:cli].
- **Refused when**: a missing automation — `not-found` [op/]. Any check `Add` refuses — `invalid` [op/].

### `Run`

- **Allowed when**: the automation exists and no thread its last run started is still running.
- **Changes**: starts a thread now, with the same program, folder and options, and sends the text. The run is kept as a manual run and the next run does not move. It does not fire while another run of the same automation is running.
- **Shows**: the automation, with the run in its history once the thread is saved.
- **Refused when**: a missing automation — `not-found` [op/]. A last run still running — `invalid`.

### `Pause`, `Resume`

- **Allowed when**: the automation exists [book:cli].
- **Changes**: a paused automation does not start another thread. A thread it already started keeps running. Resume lets a due automation start a thread again at once, so a pause longer than one interval starts one thread, not one for each missed interval. Resume also starts a new streak of runs, so the failures before it no longer count.
- **Shows**: the automation [book:cli].
- **Refused when**: a missing automation — `not-found` [op/].

### `Delete`

- **Allowed when**: the person approves the question in the app. Nothing is removed before that.
- **Changes**: removes the automation. A thread it already started keeps running.
- **Refused when**: a missing automation — `not-found` [op/]. A declined question — `invalid`, `declined: …` [op/].

### `List`

- **Allowed when**: always [book:cli]. One project when a project is set.
- **Shows**: each automation, its environment and options, and its last ten runs, oldest first. Each run has its thread, its start time and whether it was manual. The window's row is one sentence: the time in the mono face, then `·`, the program and the folder where runs start. At its right, up to seven diamonds say the last runs and the next one, and the row's last-run value says in words how the last run ended: running, waiting, done, stopping or failed. Opening an automation shows its sentence, the text it sends, its runs as a timeline where each mark names its date, how long it ran and its result, and `All runs` lists the last ten with their result and opens each run's thread. An automation whose last three runs in a row ended in an error says so in its last-run value: `3 runs failed in a row`, or `Paused: 3 runs failed in a row` once it has paused.

### `Open`

- **Allowed when**: always, and the project named, if any, exists [book:cli]. The page opens with a new automation's sentence waiting for its time, in that project, when one is named and the window is shown, opening the window if it is closed.
- **Changes**: nothing but the page.
- **Shows**: the automations page.
- **Refused when**: a missing project — `not-found` [op/].

### Due run (no operation)

- **Allowed when**: kagan is open, the automation is not paused, its time is due, and no thread it started still has a running program.
- **Changes**: starts a thread in the automation's environment with its program line and options, then sends the body through the same path as `ThreadOp::Send` once the program has started. For a chat run, the options are set before the first message. Runs of one automation do not overlap. A thread already running is left alone. After a start, the next run is the next time after that start, so time spent quit does not start a run for every missed interval. A one-time automation does not start another thread after one has been started. A run that does not start, or fails before its thread is saved, waits for its next time, or one minute for a one-time automation, and then tries again. A store read error is reported, and the next tick tries again. Opening kagan starts one run that became due while it was quit.
- **Shows**: the thread on the automation, once a run has started.

## Diagnostics

`kg diagnostics export` writes one new local file. Omit `--path` and it goes under the data directory, in `diagnostics/`. A given path is refused when the parent folder is missing or the file already exists. Each plugin's warn and error counts come from the plugin host, which reads the last 64 KiB of its log; without a plugin host the line says `not read, no plugin host`.

- **Changes**: creates that file. It names the kagan version, the schema version, and the data directory. Each thread gets its id, status, and structured cause, and whether a screen was kept. Each live terminal gets its thread, whether it is the program's or extra terminal `N`, and its containment: `tree`, `job`, or `unavailable` with the OS error. Each plugin gets its id, kind, version, and warn and error counts. Titles, end text, plugin sources, and plugin log messages are omitted. The file says a program that was still running when kagan quit has no saved screen.
- **Refused when**: the file already exists, or the folder for `--path` does not exist — `invalid` [op/]. The thread actions menu has the same export. The ended line has that button when the program failed, was interrupted, or its screen was not kept in full. A clean stop or an exit 0 does not. There is no default shortcut.

## Project

A project is a named body of work, usually one repository, with one folder on this machine. Its kind is `standard` or `personal` [CONTEXT]. The first launch creates the Personal project; its id is `personal` [book:start].

### `List`, `Get`

- **Allowed when**: `Get` needs a project id [book:cli]. `List` always [book:cli].
- **Shows**: the projects, or one project [book:cli]. Standard projects follow the person's order; Personal is last in the sidebar [docs:look].
- **Refused when**: a missing id on `Get` — `not-found` [op/].

### `Add`

- **Allowed when**: the command is given a folder path [book:cli] [op/].
- **Changes**: adds a `standard` project for that folder [book:cli] [person 2026-10-08]. The book also says this version has no such command; the CLI has it, so Add is in the contract [book:threads] [book:cli]. A new project is appended after the other standard projects.
- **Refused when**: a path the command cannot use as a project folder — `invalid` [op/].

### `Reorder`

- **Allowed when**: the id is a standard project [book:cli].
- **Changes**: moves that project before `--before`, or to the end of the standard list when `--before` is omitted [book:cli]. Dragging a project header in the sidebar does the same [docs:look].
- **Refused when**: a missing id — `not-found` [op/]. Personal, or `--before` naming Personal — `invalid` [op/].

### `SetProgram`

- **Allowed when**: the id is a live project [op/]. A program, when given, splits as a command line [op/].
- **Changes**: sets the program a new thread in that project starts with, or clears it when no program is given. A line that several rows run, such as a saved name and a known command, marks only the first of those rows in the project's menu. The program is used only while it is installed; otherwise the first installed program is the default.
- **Refused when**: a missing id — `not-found` [op/]. A program that does not split, such as one with an unfinished quote — `invalid` [op/].

### `Remove`

- **Allowed when**: a person approves, the project is not Personal, and none of its threads has a running program [op/].
- **Changes**: removes the project, its threads and their history; the project folder stays on disk [book:cli]. The project's worktree folders are retired. The question names the threads it removes.
- **Refused when**: Personal — `invalid`. A running program in one of its threads — `invalid`, naming Stop. A thread filed under another project still uses one of this project's folders that is still there — `invalid`, naming the thread and saying to move it back.

## Program

### `List`, `Discover`

- **Allowed when**: always. The default is the project's program when `--project` names one and it is installed, else the first installed known agent. A program a thread ran, a failed one, or one an automation started never changes the default. A project's program is the default only when it is listed, so a line with flags must be saved first.
- **Shows**: pinned saved programs first, then the known programs, the shell, and the saved programs that are not pinned, in their stored order [book:cli]. Programs that past threads ran are not listed. The default is marked. An installed known program is a card in the grid with its agent's mark, its name and its version, read once per app run: the probes run at the same time, and a later list takes the answer from the cache; a missing one is a card marked Not installed, which cannot start. The shell is a row with its path and no mark. A saved program is listed by its name, its line is the command, and it is installed when its first word is found on the same PATH as a known program.
- **Refused when**: `--project` names no live project — `not-found` [op/].

### `AcpCatalog`

- **Allowed when**: always. Lists every installed known program that speaks ACP, in picker order, each with the models its newest stored options event advertised, or none when the provider never ran.

### `Save`, `Rename`, `Remove`, `Pin`

- **Allowed when**: always. A name is trimmed, at most 40 characters, and has no control or bidi characters. A line is split as a command line [op/]. `kg program save <NAME> <LINE> [--acp] [--icon <PATH>]` stores the ACP flag and a local SVG icon (absolute path, at most 64 KiB, parsed as XML with no doctype, entities, scripts, external references, hidden CSS imports, or inline handlers, at most 5000 elements, 200 `use`, and `use` chains no deeper than 16); the icon is canonicalized and re-validated on read, and a missing or corrupt file falls back cleanly.
- **Changes**: `Save` stores the name, the line, the ACP flag, and the icon. A name already saved, in any case, takes the new line, ACP flag, and icon, and keeps its pin. A saved `acp: true` program runs its exact command line directly over ACP stdio (no adapter lookup), so `kg thread run --project <id> --program "<saved line>" --link acp` works identically from CLI, UI, and plugins. New thread defaults a saved `acp: true` program to `Link::Acp` and offers `Run as: Chat / Terminal`; automations offer the same. A saved program's custom SVG icon draws as its mark (`program-icon-*`, thread seal `Glyph::Custom`); when the file is missing or invalid, the letter tile (`program-mark-*`) and `Chat`/`Terminal` seals return. `kagan/programs` (`powers.areas: ["programs"]`) lists saved programs without raw host paths, saves with `${dataDir}`-confined icons, and removes only after the person approves. `Rename` gives a saved program another name, and its line and pin stay. `Remove` deletes the saved program once the person approves it in the app, the same as an automation's delete; a name that is not saved is refused before that question. A project's default or a thread that already holds its line keeps that line and lists it as a plain program. `Pin` sets or clears the pin, and pinned saved programs are listed first. None of them starts a program or writes an event. The window's buttons and these keys act on the selected row, and only a saved program has them: `PinSavedProgram` pins or unpins it, `RenameSavedProgram` opens the rename form, `DeleteSavedProgram` deletes it, and `SaveSavedProgram` saves or renames from the custom command form.
- **Refused when**: an empty name — `a saved program needs a name` — `invalid`. A name longer than 40 characters, or with a control or bidi character — `invalid`. A line that does not split, such as one with an unfinished quote — `invalid` [op/]. A `Rename` to a name another saved program already has, in any case — `a saved program named <name> already exists` — `invalid`. A name that is not saved — `saved program <name> not found` — `not-found`.

## Env

An environment variable is a name and a value that every program kagan starts gets: the global ones, and the ones set for one project, which win. A name the dynamic loader, a shell's startup file or git would run code from is refused, and a value with such a name that was stored before is not given to a program. A program started before a change keeps what it had. A thread's program never inherits `KG_DATA_DIR`, `KG_NO_START`, or another thread's `KG_ENVIRONMENT_ID`. Setup and teardown scripts (`.kagan/setup`, `.kagan/teardown`) get the same variables, global then project.

### `List`

- **Allowed when**: `--project` names a live project [op/].
- **Shows**: the names only, for the global scope or that project. A value is never returned.

### `Set`

- **Allowed when**: the name is a shell name that does not start with `KG_` and is not `PATH`, in any case, and does not start with `LD_` or `DYLD_`, is not `BASH_ENV` or `ENV`, and is not `GIT_SSH_COMMAND` or `GIT_EXEC_PATH`. The value is one line, not empty, and at most 1024 bytes. `--project` names a live project [op/].
- **Changes**: stores the value under that name, replacing one that was there. The value comes from stdin, or from a prompt that does not show it, never from the command line [book:cli].
- **Refused when**: a name or value that breaks the rules above — `invalid`, and the message never repeats the value. A request that names a thread (kagan's own terminals do) — `invalid`, which points to Settings. A missing project — `not-found` [op/].

### `Remove`

- **Changes**: forgets that name in that scope. A request that names a thread is refused, as for `Set`. A values file that cannot be read is moved aside, and the result is a warning.
- **Refused when**: the name is not set in that scope — `not-found` [op/].

## Environment

An environment is the folder a thread works in, plus a status (`creating`, `provisioning`, `ready`, `error`, `destroyed`) [CONTEXT]. The providers are project, worktree, and personal [CONTEXT]. A project checkout is unmanaged and is never removed [CONTEXT]. A worktree is managed: kagan removes it a short grace after the last unarchived thread using it is archived, and it can still be reused while it is retiring [CONTEXT]. A personal environment is kept through archive and restart; only Delete removes it, after a person approves.

### `Get`, `Branches`, `Setup`

- **Allowed when**: the id is known [book:cli]. `Branches` and `Setup` take a project [book:cli]. `Get` takes an environment [book:cli].
- **Shows**: `Get` the environment, including the removal reason when git refused to delete the worktree [book:cli]. `Branches` the local branch names, which one is current, and why the project folder cannot change branches [book:cli]. `Setup` the commit a revision names, and the setup script at it: its kind (`link` or `script`), or none when the commit has no setup file or its file mode is not one kagan knows, its first lines for the collapsed disclosure and whether they were cut, its body for the consent card cut at 256 KiB of characters with whether that was cut, its content hash, and the stored answer for that hash. None overall when the revision does not name a commit. `changes`, `pull-request` and `open` were removed as unused.
- **Refused when**: a missing id — `not-found` [op/]. A revision that starts with `-` — `invalid` [op/].

### `Restore`

- **Allowed when**: the thread had a managed environment whose folder was removed cleanly [book:threads].
- **Changes**: attaches the folder again from the branch that was left in place [book:threads]. A dirty worktree is never force-removed. A removal git refused because of files it would track stays `error`, names those files, and offers Remove again. Restore of that folder clears the reason and marks it `ready`. Restore stays available for a folder that was removed [docs:look]. A half-made managed environment that a restart finds with no thread is destroyed instead of restored [docs:architecture].
- **Shows**: the environment [book:cli].
- **Refused when**: a missing thread — `not-found` [op/]. A folder that cannot be attached — `failed` [op/].

### `Remove`

- **Allowed when**: a worktree whose removal git refused, so the environment is `error` and `Get` includes the reason.
- **Changes**: runs teardown, then `git worktree remove` with no `--force`. Teardown runs only when the pinned base commit still holds the same file and the person's answer allows scripts; it is pinned to the base commit, never the worktree's own HEAD, so a commit inside the worktree cannot approve it. A new, changed, or unapproved teardown is skipped with a `notice` naming it. Files git ignores go with the folder. Files git would track stay, and the reason names them. A refusal also posts a `notice` on the thread naming those files. A folder git no longer lists is pruned; it is deleted only when it holds nothing but tool dot-directories, and otherwise kept, with a notice naming it. A removal that fails with `is not a working tree` prunes and finishes the same way instead of sticking in `error`.
- **Shows**: done when the folder is gone [book:threads]. The refusal, when the folder is still there — `failed`.
- **Refused when**: an environment that is not waiting on that refusal — `invalid` [op/].

### `SetBase`

- **Allowed when**: the environment exists [book:cli].
- **Changes**: the branch that change counts compare against [book:cli].
- **Shows**: the environment, with that base stored [book:cli]. The window does not name the base in a strip.
- **Refused when**: a missing environment — `not-found` [op/].

## Provider

The provider on a thread is the program line that thread runs, such as `claude` or `codex` [CONTEXT]. There is no registry and no install of agent programs.

## Plugin

A plugin is a package installed from git that adds UI, commands, tools, or skills [CONTEXT]. A plugin's thread record omits the program line [docs:plugin-api]. There is no trust shortcut for a plugin an agent built [docs:self-extend]. This contract has no catalog and no marketplace command (the window's five suggested plugins are a shipped list, not an index); install is a git link or a local folder [docs:self-extend] [book:plugins]. A later index is not an Op here. A manifest with `"areas": ["audio"]` is refused as an unknown area. When loaded, its script reads its data folder as `process.dataDir`. A plugin calls another's `exports` only when the caller lists that plugin in `powers.calls` and the callee lists the name; the call waits at most 30 s [docs:plugin-api]. A plugin downloads a file only from a granted HTTPS host with a mandatory SHA-256: the body streams to a temp file and only a matching digest lands at the relative `dest` inside its data folder, and unloading the plugin cancels the stream [docs:plugin-api]. A plugin's console and host logs redact its secrets as `[secret]` and URL userinfo, query values, and fragment pairs as `***` (URL path segments stay intact), and a `maxBytes` of 0 is refused plainly. Unloading or a runtime failure cancels its in-flight fetches, and a runtime failure clears its pending timers and unloads the load at once (jobs, processes, sidecar, watches and downloads close). A plugin's script time budgets count UI-thread CPU time, not wall time: 5 s for the synchronous part of load, 50 ms for each synchronous slice of a job, event, timer or page call with a 5 s wall-clock backstop for blocking host calls, and more than 30% of UI-thread CPU time in any sliding 5 s window stops the script too; on Windows `GetThreadTimes` reports CPU time at roughly 15.6 ms resolution [docs:plugin-api] [docs:architecture]. A granted program with `"from": "data"` runs a file inside the plugin's data folder, never outside it, and a `run` call sets only the child variables its `allowEnv` names, each outside the loader, shell-hijack, injection, host, proxy and TLS denylist [docs:plugin-api]. A plugin runs at most four `fetch` and `download` calls at once and the rest wait; an HTTP failure carries `error.kind` one of `redirect-refused`, `status`, `timeout`, `too-big`, `cancelled`, `invalid`, `curl`, `curl-missing`, `io`, `malformed` or `sink`. Its tools (name, scope, description and input schema), CLI command names and usage, instructions text and skills text are part of the grant: an update that adds a tool or changes its scope, description or schema, changes a CLI command, or changes instructions or skills text, asks again. The plugin folder, its per-plugin folder and the plugin data folder are private to the person (0700 on Unix), created so and tightened on load. A granted program that can execute other programs, and the `threads` area, can run any command as the person, and the install card says so. A local `fetch` resolves only to `127.0.0.1` (a `localhost` grant is loaded as `127.0.0.1`), and a refused loopback connection says `nothing is listening on <host>:<port>`. A remote `fetch` or `download` resolves its host before each request and redirect hop, refuses a loopback, private, link-local, metadata or otherwise non-public address (including IPv4-mapped, NAT64, 6to4, IPv4-compatible and reserved forms), and connects only to the address it vetted; a granted loopback `fetch` still reaches `127.0.0.1` only.

A plugin's `powers.sidecar` keeps one granted data-folder program running while kagan is open, on one of its declared loopback ports. `kagan/sidecar` `start(program, args, { port, env? })` checks the grant, port, env names and program path (its `args` are visible to other local users in the process list; secrets go in a file in the data folder or an `allowEnv` variable), bind-tests `127.0.0.1:<port>` and `[::1]:<port>` first and refuses a busy port with `kind: "port-busy"`, then spawns with `stdin` null, the plugin's data folder as `cwd`, and the same fixed data-binary environment allowlist as `run` (dropped `KG_*`, `KAGAN_*`, `GH_*` and `SSH_AUTH_SOCK`; `env` adds granted `allowEnv` names only). It resolves once the process has spawned; starting the same program with the same args and port returns its status, and any other start while one runs is refused. An exit the host did not ask for is a crash, including exit 0: the host logs the exit code and the last 16 KiB of combined output with secrets redacted, marks the status `restarting` with `reason: "crashed"`, that code and tail, waits 1 s and then 5 s, re-runs the bind test (a busy port counts as a crash with `reason: "port-busy"`, no exit code and an empty tail), and spawns the same program, args, port and env; a failed spawn is `reason: "invalid"`; a third crash within 10 minutes marks it `failed` with the last reason, exit code and tail and `error` reading `<program> stopped 3 times in 10 minutes. Turn the plugin off and on, or reload it, to try again.` and nothing spawns again. `tail` is the program's output only, never host error text; a first spawn failure marks it `stopped` with `reason: "invalid"` and rejects `start`. `stop()` kills the tree and marks it `stopped`; unload, disable, reload, a failed load (a script crash unloads that load at once), and quit also kill its tree through the plugin's `Processes` owner, and `changed(afterSeq)` rejects with `the plugin was unloaded`. A sidecar's program runs no longer than its plugin's load; a script crash sets the plugin row's `error`, unloads that load at once (jobs, processes, sidecar, watches and downloads close), and it does not load again on the next use or on restart until the person reloads, re-enables or updates it. The next `start` after a reload starts it again. While a sidecar runs or restarts, `PluginStatus.kept` and the plugin row note (also `kg plugin list --json` `note`) say `Keeps <program> running on port <port>.`

A manifest that declares a native-view key (`ui.panels[].view`, `ui.overlay`, or a string `ui.settings`) or a `kagan` floor older than 0.27.0 is outdated. kagan keeps it installed, with its data folder, settings, secrets, approved powers and record, but never loads it or registers its contributions: no panel, status item, command, key, tool, CLI command, schedule, event, skill or theme, and its script never runs. Its Settings → Plugins row says `Made for kagan's old plugin UI. Update it to a version for kagan 0.27.0 or later.` in the needs tone, offers Update for a git install and its Disable switch, and its plugin log gets that sentence once per start. `kg plugin list --json` reports `state: "outdated"` with the sentence in `error`, `kg status` warns `plugin <id>: outdated: <sentence>`, and install and folder update refuse it with the sentence [docs:plugin-api].

### `List`, `Logs`, `Types`

- **Shows**: `List` the installed plugins [book:plugins], with `state: "outdated"` and the sentence in `error` for an outdated manifest, `error` for a start that failed (including `<program> stopped 3 times in 10 minutes. Turn the plugin off and on, or reload it, to try again.`), and `note` for the row's current note (the sidecar kept on a port, or a tool-name clash) [docs:plugin-api]. `Logs` its log and crashes; `kg` implements `--follow` by repeating the read, so the op itself never follows [book:plugins] [docs:self-extend]. The log keeps the current file and one previous file, each at most 10 MiB; a cursor past the end returns `reset` and starts at 0; a record larger than 10 MiB is rejected [docs:self-extend]. `Types` rewrites the declaration files for this version [docs:self-extend].
- **Refused when**: a missing plugin id — `not-found` [op/]. A log record larger than 10 MiB — `invalid` [docs:self-extend] [op/]. Any other log or types failure — `failed` [op/].

### `Start`

- **Changes**: nothing on disk. It asks the window to open the new-thread screen for the Personal project, titled `New plugin`, with an ask, `What should the plugin do?`, focused above the agent cards, `Run as` and the folder (`kg plugin start`). Picking a project in the sidebar while the ask is open moves the ask to that project, keeps the words and the program the person picked, including a custom one, and rereads that project's agents, and `Build plugin` starts the thread in the project the ask shows. `Build plugin` (Enter in the ask) builds one line from the words, `Build a kagan plugin that does this: <words>. Load the kg-plugin-authoring skill first, or read it with kg skill show kg-plugin-authoring, and follow it end to end.`, and starts a thread titled `New plugin` with the chosen agent, link, project and folder. A chat holds that line in its prompt box, beside the model, effort and mode chips, and a terminal has it typed in; both wait for Enter before it goes. Escape cancels the ask and shows the thread the person was on, also when the ask was reopened from itself. The ask belongs to the start screen: it goes when the person leaves that screen, so no other New thread door reopens it. On the ask screen the chat's own note is not drawn and the footer beside `Build plugin` says where the first line will wait, in the chat's box or in the terminal, so the folder choice keeps the room it needs. If no window is open, it opens one.
- **Refused when**: never.

### `Cli`

Not in `kg plugin` [book:cli]. It runs a command the plugin declares under `cli` [docs:plugin-api].

- **Shows**: exit code, stdout, and stderr [docs:plugin-api]. The project is the thread's project, else the project whose folder contains the working directory [docs:plugin-api].
- **Refused when**: the job runs past 120 seconds — `failed` [docs:plugin-api] [op/]. With no plugin host, the operation is unavailable — `failed` [docs:architecture] [op/]. That is the contract before plugins load [person 2026-10-08].

### `Command`

- **Allowed when**: the plugin declares the command, and its `when` matches: `always`, a thread on screen, or a project [docs:plugin-api] [book:cli].
- **Changes**: runs that command [book:cli]. The job has no reply body [docs:plugin-api]. A command with `"header": true` and `"when": "thread"` draws up to two compact host buttons or switches directly in the shown thread's page header before the `…` actions button, and stays a row at the top of the shown thread's actions menu, drawing its `icon` before its title when declared; the remaining header commands stay in that menu. A click runs the same path. A `"kind": "toggle"` command is a host switch: `setCommandState` and `setCommandTitle` give it per-thread or global on/off state and a plain title of at most 40 characters, redacted for secrets, reported as `on` or `off` in its `kg ui` value, and cleared on unload, disable, remove, reload or crash.
- **Refused when**: past 10 seconds — `failed` [docs:plugin-api] [op/]. Unavailable without a plugin host — `failed` [docs:architecture] [op/]. That is the contract before plugins load [person 2026-10-08].

### `New`

- **Changes**: scaffolds a plugin folder: manifest, entry, and declaration files [docs:self-extend]. `--dir` chooses the folder [book:cli].
- **Refused when**: a bad name, or a folder that is already there, which names the path and says to pick another name or folder — `invalid` [op/].

### `Check`

- **Changes**: nothing. It checks the manifest (unknown keys, schemas, web panel HTML paths that exist, and each declared icon path and safe SVG content) and the scripts (syntax, host imports `kagan.d.ts` declares, and a `gpui-*` import named with the outdated sentence). An outdated manifest is refused with its named old native-view key or old `kagan` floor and the update sentence. It does not run the plugin [docs:self-extend] [docs:plugin-api].
- **Refused when**: an invalid manifest — `invalid` [op/]. An unknown `powers.areas` entry, including `audio` and `downloads` — `invalid` [op/]. A `downloads` key or `powers.spawn` is refused. An outdated manifest, a missing web panel HTML file, a script with a syntax error, a `gpui-*` import, or an undeclared host import — `invalid` [docs:plugin-api].

### `Reload`

- **Allowed when**: the plugin is installed from a local folder [book:cli]. A person approves when powers grew or the agent text changed [docs:self-extend]. A `downloads` key or `powers.spawn` is refused.
- **Changes**: reloads the installed code of a local plugin [docs:self-extend]. Unload cancels the plugin's tasks, closes its job queue, fails its open jobs, kills processes it started, stops any sidecar running with it, and releases its port [docs:plugin-api]. Reloading an outdated plugin keeps it outdated and unloaded.
- **Refused when**: the plugin was installed from git; update it or turn it off and on instead — `invalid` [book:plugins]. The person declines — `failed` [docs:self-extend] [book:plugins] [op/].

### `Preview` (`Start`, `Stop`, `List`)

A preview runs a local plugin in a hidden kagan of its own, so the person's window stays as it is [docs:self-extend].

- **Allowed when**: `Start` names a folder the plugin is in, and the person approves its powers in their own window on the calling thread (or standalone without one). The question is `Preview <name> <version> (<id>) in a hidden kagan?`, with the same power lines as an install. `Stop` and `List` need no approval. Inside a preview, `Start` and `Stop` are refused, and so is every question where it starts (an approval, a thread delete, a thread ask): the message is `this is a preview kagan; no one can answer here. Run this without KG_DATA_DIR and KG_SOCKET set`.
- **Changes**: `Start` makes `<data>/previews/<id>/` with a data folder that holds the plugin as approved, starts an offscreen kagan on the folder's socket, and starts a reload watch on the plugin folder. It prints, in the person's shell, the id and two lines: one that puts `KG_DATA_DIR` and `KG_SOCKET` in front of a `kg ui` command, and one that stops it. `--json` gives `id`, `plugin`, `name`, `threadId`, `path`, `dataDir` and `socket`. A second `Start` for the same plugin on the same thread replaces the first, and the old one ends after the new one answers. `Stop` asks the preview's kagan to quit over its socket, waits up to 3 seconds for it to exit, kills the processes it started that are still alive, and removes the folder. A preview ends the same way when its thread is archived or deleted. When the person's app quits, each watch is killed and each preview is asked to quit, without a wait. A folder left by a crash is removed by the next `Start`, unless its kagan still answers. `List` shows only the previews still running.
- **Refused when**: the person declines, and nothing is written or started. A folder that is not a plugin is refused with the reason `kg plugin check` gives. The hidden kagan does not answer within 20 seconds, or stops before it answers, and the error gives the end of its log; the folder is removed. The socket path would be longer than the platform limit, which is refused before anything is approved. `Stop` of an unknown id lists the running ids. A reload in a preview whose powers grew fails with `powers grew (...); run kg plugin preview start again so the person can approve them`, and the last approved code keeps running.

### `Schedule` (a manifest entry, no operation)

- **Allowed when**: the plugin is enabled and its manifest declares `schedules` with `every` from 1 to 1440 whole minutes [docs:plugin-api].
- **Changes**: runs the plugin's `schedule` job every interval while kagan is open, loading the plugin for the run if needed. Runs never overlap [docs:plugin-api].
- **Refused when**: an interval out of range or a duplicate id — the manifest is refused at install and check [docs:plugin-api]. A run that fails or passes 2 minutes is logged to the plugin log; a timeout retires that load so the next run starts a new one, and the next wait still starts.

### `Dev`

- **Allowed when**: the path is an installed local plugin [docs:self-extend].
- **Changes**: watches the folder and reloads on each change; there is no build step [docs:self-extend]. Each reload uses the same approval as `Reload` [docs:architecture].
- **Refused when**: a declined approval — `failed` [docs:architecture] [book:plugins] [op/].

### `Remove`

- **Allowed when**: a person approves [book:plugins].
- **Changes**: removes the installed plugin [book:plugins]. Nothing is removed until they approve; declining ends the command [docs:plugin-api].
- **Refused when**: the person declines — `failed` [book:plugins] [op/]. An agent cannot answer.

### `Install`

- **Allowed when**: the source is `git:<url>@<ref>` or a local folder [book:plugins]. A person approves the powers [book:plugins].
- **Changes**: installs that commit. A local folder is linked, not copied [book:plugins] [docs:self-extend]. `--plugin` names which plugin in a repository [book:cli]. The install screen shows powers and folder settings in plain words [docs:plugin-api]. A `downloads` key or `powers.spawn` is refused. `powers.read` entries must be folders under the home directory; the data directory, `~/.ssh`, and `~/.gnupg` are refused, and so is a path that escapes home [docs:plugin-api]. An older app than the manifest's `kagan` version refuses [docs:plugin-api].
- **Shows**: the powers question, then the installed plugin [book:plugins].
- **Refused when**: the person declines — `failed` [book:plugins] [op/]. A manifest the check would reject, including an outdated native-view manifest or a `kagan` floor before 0.27.0 — `invalid` [docs:plugin-api] [op/].

### `Update`

- **Allowed when**: the plugin was installed from git [book:plugins] [docs:plugin-api]. With `--all`, each git plugin is fetched in turn; one whose update adds powers is not moved and is listed under `needs_approval`, so the person approves it alone.
- **Changes**: moves to the latest commit [book:cli]. The same code keeps running until then [book:plugins]. An update whose powers grew asks again. A `downloads` key or `powers.spawn` is refused. An update whose fetched manifest is outdated is refused with the sentence. For an outdated git plugin (its stored manifest or the fetched one declares a native-view key or an old `kagan` floor), kagan resolves the recorded ref as usual; if that ref is a tag or a commit, or the fetched manifest is outdated, kagan lists the repository's tags, sorts them by semver and takes the highest tag (`vX.Y.Z` or `<plugin>/vX.Y.Z`) whose manifest matches the plugin id, fits 0.27.0 or later, and is not outdated, then shows the normal approval card for that tag. When no tag fits, it fails with `no version for kagan 0.27 yet`. With `--all`, each plugin is updated in turn; the result names the plugins that moved, each that needs approval, and one line for each that failed, and a failure does not stop the others.
- **Refused when**: the person declines a wider update — `failed` [book:plugins] [op/]. Neither a plugin id nor `--all`, or both — `invalid` [op/]. No fitting tag for an outdated git plugin — `invalid` with `no version for kagan 0.27 yet` [docs:plugin-api].

### `Outdated`

- **Shows**: each git plugin whose ref now names a different commit from the one installed: its id, name, the installed commit and the latest one. A ref no branch or tag names, that the installed commit starts with, is a commit pin and is skipped, because it cannot move. A plugin that cannot be read is named with its error, and the others are still checked. Nothing is installed, moved or kept. The check asks the remote with `git ls-remote`, so it does not download a plugin; an annotated tag is compared by the commit it names. A git error shows no credential from the source URL.
- **Refused when**: never.

### `Enable`

- **Allowed when**: the plugin is installed and disabled [book:plugins].
- **Changes**: loads it on next use [docs:plugin-api] [book:plugins]. Discover registers contributions without running the script; load runs on first use [docs:plugin-api].
- **Refused when**: a missing id — `not-found` [op/].

### `Disable`

- **Changes**: the plugin is not loaded [book:plugins]. A failed load is shown on the row with the reason from its log; it is not unloaded on its own. Disabling also stops its sidecar and kills its process tree.
- **Refused when**: a missing id — `not-found` [op/].

### `Config`

- **Changes**: reads, writes, or clears one plugin setting, through `Config.Get`, `Config.Set` and `Config.Clear` below [docs:plugin-api] [book:cli]. A folder setting is approved on the calling thread [book:cli].
- **Refused when**: a declined folder approval — `failed` [book:plugins] [op/].

### `Use`

- **Changes**: saves which plugin fills a slot, `threads`, `review` or `chat`, as the preference `slot.<slot>`; `kagan` is the built-in. The window switches at once [op/]. A `chat` plugin draws only the transcript body, and only while an ACP thread is on screen. A center web panel, a `replaces: "review"` or a `replaces: "chat"` page, keeps its pending approval or question reachable through a native GPUI approval strip docked above the web frame; the strip shrinks the webview bounds so the page cannot cover it, and clicking it, pressing Enter or Space on it, or the terminal key focuses the native card or Questions drawer without closing the panel.
- **Refused when**: the plugin is not enabled or offers no panel that replaces that slot — `invalid` [op/].

### `Rail`

- **Changes**: `hide` adds the plugin's id to the preference `rail-hidden`, a list of plugin ids, and `show` takes it out. While listed, the shelf draws none of the plugin's doors: its left tool and each of its pages [book:window]. The plugin keeps running. Its panels, pages, commands and palette entries still open from menus, `kg` and the command palette. Nothing asks the person. Removing the plugin takes its id out of the list. Kagan's own doors and rooms cannot be hidden.
- **Refused when**: `hide` for a missing id — `not-found` [op/]. `show` always succeeds, so a stale id left in the list can always be cleared.

## Skill

A skill is a folder with a `SKILL.md`: a lowercase hyphenated `name` that matches the folder, a `description`, then the instructions [docs:self-extend] [book:skills]. Its frontmatter accepts multi-line plain, single-quoted and double-quoted scalars, folding continuation lines the YAML way (a blank line becomes a newline); anchors and aliases are refused, and a frontmatter error names its 1-based line, `line 3: ...`. Sources, lowest first: bundled, plugin, user (`<dataDir>/skills`), project (`<project>/.kagan/skills`) [docs:self-extend]. A higher source overrides a lower one with the same name. Two skills with the same name in one source are both dropped, and `List` shows the error. A user or project skill whose name starts with `kg-` is dropped with an error; that prefix is reserved for bundled and plugin skills. A plugin's skills are the folders its record holds: set on install, update, reload, and at each app start, not read from `kagan.json` on each list. Every start with agent integration writes the resolved kagan skills (bundled, plugin, user, project) to an immutable per-content catalog, and exposes it natively to the known programs. `List`, `Show` and `Files` read the four kagan sources. When a running plugin declares a `kg` command, `kg-plugin-commands` is generated from the running plugins on each read and listed as bundled; it is absent otherwise.

### `List`

- **Shows**: the visible skills and the per-source duplicate errors [book:skills]. `--project-id` picks the project skills [book:cli].
- **Refused when**: nothing in the sources names a hard failure. The duplicate case is reported in the result, not as a refusal.

### `Show`

- **Allowed when**: one skill has that name after overrides [book:skills].
- **Shows**: the skill and its body [book:cli] [docs:self-extend].
- **Refused when**: an unknown name, including one dropped as a duplicate in its source — `not-found` [op/] [person 2026-10-08].

### `Files`

- **Shows**: the skill's file paths. A bundled skill's files are real files under `<dataDir>/agent/bundled/<hash>` [docs:self-extend] [book:skills].
- **Refused when**: an unknown name — `not-found` [op/].

### `New`

- **Changes**: writes a skill folder into user skills, or into the project when `--project` is set [book:skills] [docs:self-extend]. Its SKILL.md starts from `--template` (`blank`, `review-pr`, `release-notes`, or `debug-test`; `blank` by default).
- **Refused when**: a name that is not lowercase and hyphenated, starts with `kg-`, or already exists in that source — `invalid` [docs:self-extend] [op/] [person 2026-10-08].

### `Add`

- **Changes**: copies an existing skill folder into user skills, or into the project when `--project` is set [book:skills].
- **Refused when**: a path that is not a skill folder, or a skill name that starts with `kg-` — `invalid` [op/].

### `Open`

- **Changes**: nothing on disk. It asks the window to show the Skills page (`kg skill open`). If no window is open, it opens one.
- **Shows**: the page opens on its search field, so the keyboard starts on the page's own control.
- **Refused when**: never.

### `Start`

- **Changes**: nothing on disk. It asks the window to show the Skills page with the New skill box open and focused, ready for what the skill should do (`kg skill start`). Build skill then starts a Personal thread whose agent writes the skill and checks it. If no window is open, it opens one.
- **Refused when**: never.

### `Update`

- **Allowed when**: the skill is a user or project skill.
- **Changes**: replaces the whole `SKILL.md` with the text given, frontmatter included. The file is written as-is, unless it has changed since the window read it: then nothing is written and the call is refused. `kg skill update` does not send that check.
- **Refused when**: an unknown name — `not-found` [op/]. A bundled or plugin skill — `invalid`; or text whose frontmatter does not parse, or names another skill — `invalid`; or a description or hint with a control or bidi mark — `invalid`; or the file changed since the window read it — `invalid`.

### `Remove`

- **Allowed when**: the skill is a user or project skill [book:skills] [docs:self-extend].
- **Changes**: deletes that skill folder [book:skills]. A folder that is a link is not listed, so Remove does not find it.
- **Refused when**: an unknown name — `not-found` [op/]. A bundled or plugin skill — `invalid` [book:skills] [op/] [person 2026-10-08].

## Section

A section is a user-named group that threads can be filed under in the sidebar [CONTEXT].

### `Create`

- **Changes**: creates a section, and files the given thread under it when a thread id is passed [book:cli].
- **Refused when**: an empty name, a name with a control or bidi mark, or a name that already exists — `invalid` [person 2026-10-08] [op/].

### `Rename`

- **Changes**: renames the section [book:cli].
- **Refused when**: a missing section — `not-found` [op/]. An empty name, or a name with a control or bidi mark — `invalid` [person 2026-10-08] [op/].

### `Delete`

- **Changes**: removes the section. Threads in it stay, unfiled [book:cli].
- **Refused when**: a missing section — `not-found` [op/].

### `File`

- **Allowed when**: the thread exists, including an archived thread [book:cli] [person 2026-10-08].
- **Changes**: files the thread under the section, or clears the section when the id is omitted [book:cli].
- **Refused when**: a missing thread or section — `not-found` [op/].

## Saved prompt

A saved prompt is stored text the person can send, with a title, a body, and a starred flag. It is not a question waiting for an answer [CONTEXT]. Rows live in SQLite. Add, edit, and star are serialized. Search and send are not, and send follows `ThreadOp::Send`. Delete waits for the person's approval, so it is not serialized.

### `Add`

- **Allowed when**: the title trims to at most 200 characters with no control or bidi character, and the body has text other than control characters and is at most 1 MiB [op/]. The text is the body, or `--file` (`-` for stdin) when no body is given.
- **Changes**: stores the trimmed title, the body as given, and starred off. The id starts with `svp_`.
- **Refused when**: an empty title or body, a body of only control characters, a longer title, a control or bidi character in the title, a title another saved prompt has (ignoring case, so titles are unique), or a body over 1 MiB — `invalid` [op/].

### `Edit`

- **Allowed when**: the saved prompt exists, and the title and text pass `Add`'s checks [op/].
- **Changes**: stores the trimmed title and the body as given. The star and the id stay.
- **Refused when**: a missing id — `not-found`. An id that is not a plain identifier, an empty title, or a body with no text — `invalid` [op/].
- **Shows**: the saved prompt. The window's row `…` menu opens Edit, which shows the same form as New with the prompt's title and text in it, and its Save sends `Edit`; Edit has `secondary-e` on macOS and `ctrl-shift-k e` elsewhere.

### `Search`

- **Allowed when**: the text is at most 256 characters. Empty text lists every saved prompt [op/].
- **Shows**: saved prompts whose title or body contains the text, ignoring case for ASCII letters only. A `%`, `_`, or `\` in the text is literal. Starred rows come first, then title, then id.

### `Star`

- **Changes**: sets the starred flag.
- **Refused when**: a missing id — `not-found`. An id that is not a plain identifier — `invalid` [op/].

### `Delete`

- **Allowed when**: the saved prompt exists, and the person approves the delete in the app.
- **Changes**: removes the saved prompt once the person approves. Nothing is removed before that.
- **Refused when**: a missing id — `not-found`, before any question. An id that is not a plain identifier — `invalid` [op/]. A declined question — `invalid`, `declined: …` [op/].

### `Send`

- **Allowed when**: the saved prompt exists and `thread_id` names a thread. The CLI reads `thread_id` from `KG_THREAD_ID` when it is not given. The window passes the thread it shows, and shows "No thread is shown." when Settings covers it.
- **Changes**: types the body into that thread and presses Enter, through the same path as `ThreadOp::Send`. A chat thread takes the body as a prompt, which waits behind a running turn.
- **Refused when**: a missing saved prompt — `not-found`. A missing thread — `not-found`. An id or thread id that is not a plain identifier — `invalid`. The same refusals as `ThreadOp::Send` [op/].

## Diff

A thread environment's diff reads git and never writes the worktree [book:cli]. Scopes are uncommitted, the branch against a base, and one commit [docs:look] [book:cli].

### `List`

- **Allowed when**: the thread has an environment git can read [book:cli]. `branch` may name a base; `commit` may name a rev [book:cli].
- **Shows**: the changed files in that scope [book:cli]. Each row shows the kind, the path, and the counts. Nothing marks a file as the agent's. When the thread's folder is not itself a repository, `List` reads every direct, non-hidden repository folder one level down and returns them in `repos`, each with its name, chosen worktree, git worktrees (each path and branch, main checkout first) and changed files; `--worktree` picks a worktree per repository by path, defaulting to the worktree whose canonical path is that repository folder and otherwise the first. A repository with no base branch in Branch scope keeps its section with `note` of kind `noBase` and says to switch to Uncommitted; one whose changes cannot be read keeps it with `note` of kind `failed` and the reason, naming why and what to do. A repository folder that is gone is left out of `repos` and the discovery is read again, never reported as a missing git. The other repositories still list. Repository discovery and worktree lists are reused until the folder's direct entries change or 30 seconds pass. A folder that is itself a repository keeps the flat reply and `repos` is empty.
- **Refused when**: a missing git (`git is not installed`) or a missing base — `failed` [docs:architecture] [op/]; a read in a folder that is gone says `this repository is gone`.

### `Show`

- **Allowed when**: the path is in that scope [book:cli]. In a folder that holds several repositories, `--worktree` names the worktree of the repository that holds the path.
- **Shows**: that file's diff and its new side [book:cli]. Opening it shows the review page in the center: the hunks at once, read-only. The page draws the diff inline or side by side, old on the left and new on the right, through `WindowOp::ToggleReviewSplit`, `kg window toggle-review-split`, or Alt+S; the choice is saved as `main.review-split`, and a pane too narrow for two code columns draws inline while keeping it. A comment belongs to a line's canonical side, the one both layouts draw: a removed line's old side, every other line's new side, and it sits under that side's column. Select All then Copy copies the shown patch to the clipboard and shows the `Copied` toast, and the line selection clears.
- **Refused when**: the same git errors as `List` — `failed` [docs:architecture] [op/].

### `Commits`

- **Shows**: commits that can be reviewed, newest first [book:cli].
- **Refused when**: a missing git — `failed` [docs:architecture] [op/].

### `Open`

- **Allowed when**: `thread_id` names a thread, and `line`, when given, is at least 1. `--scope`, `--base`, `--rev` and `--worktree` set the review scope and filter; `--side` defaults to new [book:cli].
- **Changes**: shows the thread when it is not already shown, applies the scope and filter, opens the Review page on `path` or the Changes tab when no path is given, and scrolls to the line, unfolding it when needed.
- **Refused when**: no window is open — `not-found`; an invalid field — `invalid` [op/].

### `Annotate`

- **Allowed when**: `path` and `body` are non-empty, `body` is at most 4096 bytes, `line` is at least 1, `end` is not before `line`, and the thread holds fewer than 200 agent annotations. `--scope` defaults to uncommitted, `--side` to new and `--kind` to note [book:cli].
- **Changes**: adds an in-memory agent annotation for the window session and returns it with an `ann_N` id. Agent annotations stay separate from user review drafts and never enter Send review. Each renders inline below its anchor line on its side in both inline and side-by-side diffs with its kind, Reply and Dismiss; Reply opens a user comment draft anchored to the same side and range, and Dismiss removes the annotation. Files with annotations show a count in the review file tree.
- **Refused when**: invalid fields — `invalid`; the thread is at 200 annotations — `invalid`; no window is open — `not-found` [op/].

### `Annotations`

- **Shows**: active agent annotations for the thread, filtered by `--scope` and the optional path [book:cli].
- **Refused when**: an invalid thread id — `invalid`; no window is open — `not-found` [op/].

### `Clear`

- **Changes**: removes matching agent annotations by `--id`, by `--path`, or all of them with `--all`.
- **Refused when**: none of `--id`, `--path` or `--all` is given, or a given `--id` or `--path` is empty — `invalid`; no window is open — `not-found` [op/].

## Preview

One file, read-only, in the Preview tab of the right sidebar [docs:look]. The window shows the file on screen from a review, one the person picks, or a `file://` link clicked in a chat; `kg preview show` shows it in the tab and opens the named thread first [book:cli]. Nothing is edited, saved, searched or fetched, and there is no plugin entry.

### `Show`

- **Allowed when**: a thread names the file, in which case a relative path joins that thread's environment folder and the resolved path must stay inside it; with no thread the path must be absolute. A folder, a missing file and a special file are refused — `invalid` and `not-found`. `--thread-id` defaults to `KG_THREAD_ID` [op/].
- **Shows**: `path`, the resolved `absolute` path, `bytes` and one kind: text, Markdown, CSV/TSV, an image's format and pixel size, or one sentence saying why nothing is shown. Extension picks Markdown and CSV; PNG and JPEG magic bytes pick the image; any other UTF-8 file is plain text. Text and Markdown stop at 1 MiB, 2,000 lines and 4,000 bytes a line; CSV/TSV also at 100 rows, 20 columns and 120 characters a cell; images at 35 MiB and 40 megapixels. A NUL byte in the first 8 KiB is binary and invalid UTF-8 is refused, never guessed; a UTF-8 BOM is dropped and CRLF becomes LF. A file past a cap shows no content and says so in one sentence.
- **Refused when**: the path leaves the thread's folder, or a relative path has no thread — `invalid`. An empty path or one with a control character is refused by `check` [op/].
- **Notes**: an image's bytes never travel in the reply; the window reads the path again, canonicalizes it, and checks it against the thread's folder before drawing.

### `Prototype`

- **Shows**: the page an agent's `prototype` fence carries, from Open in Preview in the chat, filling the tab under its header and still inert under the chat's policy. The Preview tab runs the page's own script only after `Run scripts` is pressed; a change of page, a thread switch or a closed tab returns it to inert. It reads no file, so the header draws no Copy path and the tab has no file behind it. The bytes are the page's own size.
- **Changes**: asking for a file replaces the page, and a thread switch closes the tab.

## Surface

A plugin surface is a left tool, a center page, or a right tab its manifest declares [CONTEXT] [docs:plugin-api]. A center page declaring `"follows": "thread"` keeps the shown thread's right-panel tabs beside it; one without keeps them hidden. A web panel's `load(panelId, url)` requires a granted http or https address, while in-panel navigation also permits `about:blank`, `about:srcdoc` or a `blob:` URL of an allowed origin, staying on the plugin origin or a granted address with a loopback grant also covering `localhost` and `*.localhost` names on its port; every other scheme or host is refused. A command names the plugin and the panel id, and `Open` succeeds only once the target is in the drawn frame. A web panel's page is read in any open window through the Browser tab's fixed snapshot script, while mutating page verbs run only in a plugin preview window and elsewhere return `web panel actions are allowed only in a plugin preview window; snapshot works in any window`; a page loaded from a web address is snapshot-only, so its snapshot is read and actions are refused, and host messages to the page are dropped [docs:ui-driver]. A panel slot's focus is a tab stop, and focusing it gives the page the keyboard. At the page's first or last focusable control, or when the page has none, Tab or Shift+Tab releases the page keyboard and moves host focus to the next or previous host control; this applies only while the page holds the keyboard. A page whose web process stops is rebuilt once; if it stops again the panel says `The page stopped. Close and reopen the panel, or toggle it in the Plugins list, to try again.`, and a replacement slot falls back to the built-in. A preview's window is never on screen, so a page that pauses on `visibilitychange` or waits for focus does not answer; the watch also reloads the plugin once just after start, so refs from before that reload die and the next snapshot names new ones. A `replaces: "threads"` panel reads each sidebar thread's host-resolved `indicator` and `indicatorLabel` through `threads.sidebar()`, resolved from the same precedence as the built-in sidebar (`needs > failed > working > ended > unread > idle`), and `host.openNewThread({ projectId? })` opens the New thread screen scoped to that project (or the default project when none is given; a missing project is refused). Its page keeps the same Escape, Tab-release, `Cmd+Alt+B` built-in fallback and `data-thread-id` row convention as the contract in [docs:plugin-api].

### `List`, `Threads`

- **Shows**: `List` every declared surface with its plugin, id, title, placement, `open` and `visible`; `visible` is true only while the body is in the drawn frame. `Threads` shows the threads list in the left sidebar.
- **Refused when**: never.

### `Open`, `Close`

- **Allowed when**: `Open` names a declared panel; `Close` names an open one.
- **Changes**: `Open` shows the surface at its placement and delivers props to the plugin once it is drawn; opening the same view again keeps it. `Close` closes a left tool, a center page, or a right tab. Sidebar open flags are written only after the frame that draws them.
- **Shows**: done.
- **Refused when**: a panel the plugin did not declare — `not-found` — or one that is not open, for `Close` — `invalid`; a change still waiting for its frame — `a surface change is already waiting for its frame` — `failed`; a target that never painted — `failed`, naming the body; no window — `failed`.

### `Snapshot`

- **Allowed when**: the named panel's page is held by the window.
- **Shows**: the page's address, title, controls with a `ref` each, readable text, and whether either was cut — the Browser tab's own reading. A password input's value is never shown.
- **Refused when**: a panel that is not open — `the web panel is not open; open it with kg surface open` — `not-found`; a page that does not answer within 10 seconds — `the page did not answer within 10 seconds` — `failed`; an answer that is empty or not JSON — `the page could not be read; take the page over or try again` — `failed`.

### `Click`, `Fill`, `Type`, `Press`, `Select`, `Scroll`

- **Allowed when**: the named panel's page is held by the window, the window is a plugin preview window, and the page was not loaded from a web address.
- **Changes**: runs the same fixed script as the Browser tab's verb of that name on the ref the last snapshot gave: `click` the control, `fill` its text, `type` into the focused control, `press` one key, `select` an option, or `scroll` the page by `dy` pixels.
- **Shows**: done.
- **Refused when**: a window that is not a plugin preview window — `web panel actions are allowed only in a plugin preview window; snapshot works in any window` — `invalid`; a page loaded from a web address — `a page loaded from a web address is snapshot-only; actions do not drive it` — `invalid`; a ref that is not on the page — `ref N is not on the page; take a fresh snapshot` — `not-found`; a `file` input — `a page cannot choose a file; the person uploads it` — `invalid`; empty text for `type` or text over 1 MiB — `invalid`; an empty key, or one that is neither a named key nor one character — `invalid`; no option matching the value or label — `invalid`, listing up to ten labels; a panel that is not open — `not-found`; no window — `failed`; a page that does not answer within 10 seconds — `failed`.

## Ui

`kg ui` drives the native window without the operating system's mouse or keyboard, including while the window is in the background [docs:ui-driver]. Input goes through the window's own event dispatch [docs:ui-driver] [docs:architecture]. `--window` is a zero-based index into kagan's own open windows (the main and About windows); the default is 0 [docs:ui-driver]. The app must already be running with a window; `Open` installs the driver [docs:ui-driver]. Synthetic input cannot answer a person-only approval [docs:ui-driver]. A pending page snapshot or action does not hold the workspace queue, so a person can answer an approval while it waits.

### `Snapshot`

- **Allowed when**: a window is open [docs:ui-driver].
- **Shows**: the observed elements: stable ids, role, label, value, bounds, focused, disabled, visible, and hint [docs:ui-driver] [book:cli]. A web panel is a document named by its panel title; its children are the page's controls with refs `<panel-node-id>/<n>`, role, name, value, disabled, selected from checked, and focus. If one page's snapshot fails, the rest of the tree stays and that document gets a `<panel-node-id>/note` label saying the page could not be read, with the reason in its hint.
- **Refused when**: no driver — "the ui driver needs a kagan window" [docs:ui-driver] — `failed` [op/].

### `Click`

- **Changes**: a left click at the element center [docs:ui-driver]. A web page ref runs the Browser tab's click script on that page control, only in a plugin preview window.
- **Refused when**: a missing element — `not-found` [op/]. A click that would answer a person-only approval returns "person-only approvals cannot be answered with kg ui" [docs:ui-driver] — `invalid` [op/]. A web page action outside a plugin preview window — `invalid`. A page loaded from a web address refuses actions — `invalid`.

### `Fill`

- **Changes**: sets the web page control the ref names to the text, through the Browser tab's fill script.
- **Refused when**: a ref that is not a web page ref — `invalid`; text over 1 MiB — `invalid`; a page action outside a plugin preview window — `invalid`; a page loaded from a web address — `invalid`; the page's own refusals as Browser `Fill`.

### `Type`

- **Changes**: sends the text to the focused control [docs:ui-driver].
- **Refused when**: the person-only message above, when the keys would answer [docs:ui-driver] — `invalid` [op/].

### `Press`

- **Changes**: presses enter, escape, tab, a letter, or an arrow on the web page's focused control through the Browser tab's press script.
- **Refused when**: a ref that is not a web page ref — `invalid`; a page loaded from a web address — `invalid`; the Browser `Press` refusals.

### `Select`

- **Changes**: chooses an option in the web page's `<select>` control the ref names through the Browser tab's select script.
- **Refused when**: a ref that is not a web page ref — `invalid`; a page loaded from a web address — `invalid`; the Browser `Select` refusals.

### `Key`

- **Changes**: sends a keystroke such as escape or a shortcut [docs:ui-driver] [book:cli].
- **Refused when**: the person-only message above [docs:ui-driver] — `invalid` [op/]. A key name that is neither one character nor a named key such as `escape`, `enter` or `f5` — `invalid`, and nothing is sent.

### `Attach`

- **Changes**: attaches a file to the shown chat's prompt, through the same read and limits a drop takes. It is the driver's way to reach a state that otherwise needs a system file dialog, and it is refused on a screen with no chat.
- **Refused when**: a window with no chat, or a window index with no window — `not-found` [docs:ui-driver] [op/]. A file that is a folder, cannot be read, or is over 35 MiB — the chat says so in its box and the op still returns done, as a drop does.

### `Scroll`

- **Changes**: scrolls the element by `dy` pixels: negative scrolls down, positive scrolls up [docs:ui-driver]. On a web page ref it scrolls that page through the Browser tab's scroll script.
- **Refused when**: a missing element — `not-found` [op/]. A page loaded from a web address — `invalid`.

### `Drag`

- **Changes**: presses `from`, moves onto `to` at `--at` and releases [docs:ui-driver]. Two web page refs on the same panel run one page script of pointer and mouse moves, with HTML5 drag-and-drop events when the source is draggable; a native drag stays native.
- **Refused when**: a missing native element — `not-found`; a page loaded from a web address — `invalid`; `--hold` or `--within` on web page refs — `invalid`; a drag across a native control and a web page ref — `invalid`; two web page refs on different panels — `invalid`; a drag already held — `invalid`.

### `Screenshot`

- **Shows**: a PNG at the given path, without focusing the window [docs:ui-driver] [book:cli]. On macOS the window renders its own scene and any visible page pixels, on screen and offscreen, so no Screen Recording permission is needed and the capture is current. Windows captures a visible window with `PrintWindow`, or the last presented buffer when it is covered; an offscreen window renders its own scene on macOS only.
- **Refused when**: a platform without capture — `failed` [docs:ui-driver] [op/]. An offscreen window on a platform without offscreen capture — `failed`, `screenshot unavailable`. No window — `failed` [docs:ui-driver] [op/].

### `Resize`

- **Changes**: `kg ui resize <width> <height>` sets an offscreen window's size.
- **Refused when**: a window a person sees — `invalid`, `UI_RESIZE_VISIBLE`.

### `Design`

- **Changes**: opens the design gallery in the center of kagan's main window, which it opens when none is open: the type scale, the space scale, every palette token as a labelled swatch, the kit's button variants in their ready and disabled states, and the fixed sizes and new tokens, on the live theme, mode and Density [docs:look]. It has no `--window`, no key, and no command-list row. Close takes the keyboard when the page opens; Tab walks its controls and wraps inside the page; Escape closes it.
- **Refused when**: no window — `failed` [docs:ui-driver] [op/].

## Browser

`kg browser` gives the thread named by `KG_THREAD_ID` its own Browser tab session's active tab. The Browser panel keeps multiple tabs in a compact strip inside its chrome: each tab shows a hostname or `New tab`, marks the active tab, and has a close button beside the `+` new-tab button. Switching tabs swaps the visible page and syncs the address field, navigation controls, and that tab's note and passkey banner. Closing the active tab selects its next neighbor, or the previous one when it was last; closing the last tab resets the panel to one fresh empty tab. Every thread has its own browser session with its own tabs and pages; threads never block, refuse or show each other's pages. Archiving or deleting a thread drops its browser session. Hidden pages of background threads without an agent are capped at four across threads: beyond that, the least recently used background session's open pages are closed while its tabs and addresses stay, and an agent-driven session keeps its pages until its 30 idle minutes end. Every page verb targets the active tab unless `--tab <id>` names another; `tabs`, `tab-new [--url <URL>]`, `tab-select <id>` and `tab-close [--tab <id>]` list and manage tabs. `click`, `hover`, `fill`, `type`, `press`, `select` and `scroll` act on that page through fixed host scripts. `wait`, `console` and `eval` read or wait on that page, and `screenshot` captures only the page's own pixels to a PNG and prints its saved path. On Windows the agent page has WebView2's default script dialogs off, and on Linux every page dismisses script dialogs, so a page's `alert`, `confirm` or `prompt` cannot stall a command; macOS shows no script dialogs. The page is private, as the person's is: only http and https, no camera or microphone, no new windows, no downloads. The page carries a startup script that wraps `navigator.credentials.get` and `navigator.credentials.create` when given a `publicKey` option and reports a synchronous throw or rejected promise to the host over the page IPC channel, without intercepting a successful native ceremony. On a report that tab shows a dismissible banner, `Passkeys may not work here. Continue in your system browser.`, with `Continue in System Browser`, which opens the tab's current URL through Open in external browser, and Dismiss; navigation or Dismiss clears it. The page also carries a startup script that keeps a bounded ring buffer of `console.log`, `console.info`, `console.warn`, `console.error`, window error events and `unhandledrejection` entries, at most 200 entries of at most 2,000 characters each; navigation starts a fresh buffer and `reset_session()` drops the old page's buffer with its document. Native WebAuthn stays as the platform webview provides it: the Windows page keeps its persistent `browser-profile` userDataFolder and macOS keeps WKWebView's default website data store, so passkeys and logins survive restarts. The first command after 30 idle minutes ends the browser session and fails with `the browser session ended after 30 idle minutes`, and the page stays as the person's. Take back page, `close`, closing the tab, closing the window, or quitting ends it; the page then belongs to the person again. Showing another thread hides the page but does not end the browser session, and the Browser tab with its tabs comes back with that thread. A Linux window that is not on X11 fails with `The browser needs an X11 window. On Wayland, start kagan where DISPLAY is set (XWayland) without GDK_BACKEND=wayland (e.g. GDK_BACKEND=x11).` A Wayland-native window is the `GDK_BACKEND=wayland` choice on a HiDPI session: crisp scaling with no page; a stock `GDK_BACKEND=wayland,x11,*` session uses X11 so the page works, with inherited `GDK_SCALE` ignored under XWayland and `KG_SCALE` as the scale override. A plugin with the browser area calls the same page verbs through `kagan/browser` and names the thread on each call.

### `Open`

- **Allowed when**: always; the open lands in this thread's own browser session.
- **Changes**: takes the target tab, `--tab <id>` or the active tab by default, and loads the URL. macOS and Windows drop the person's page in that tab; Linux loads the new address in the same native page. A bare name gets https, a local host gets http, and anything that is not http or https is refused. It shows the tab, opens the right sidebar, and selects it only when the caller is the thread on screen, and it never takes the keyboard. Other threads' browser sessions are left alone.
- **Shows**: the driven page: thread id, thread title, url, title, and whether the tab is drawn.
- **Refused when**: an empty or non-web address — `type a web address, such as example.com` — `invalid` [op/]. No window — `browser control needs a kagan window` — `failed`. A Linux window that is not on X11 — `The browser needs an X11 window. On Wayland, start kagan where DISPLAY is set (XWayland) without GDK_BACKEND=wayland (e.g. GDK_BACKEND=x11).` — `failed`.

### `Status`

- **Allowed when**: this thread's browser session is driven by its agent.
- **Shows**: the same fields as `Open`, read from the target tab's page.
- **Refused when**: no browser session — `no browser session; run kg browser open <url> first` — `not-found`. A page that does not answer within 10 seconds — `failed`.

### `Snapshot`

- **Allowed when**: this thread's browser session is driven by its agent.
- **Shows**: the url, title, each control with a ref and its role, name, value, focused, disabled and checked, then the page text. Refs are numbered from 1 in document order and are valid until the next snapshot or a navigation. Links, buttons, inputs other than hidden ones, selects, textareas, summaries, editable elements, `[tabindex]`, elements with a role, and headings are listed; an iframe is named and not inspected. Hidden elements, `aria-hidden` elements and hidden inputs are left out. A password control never reports a value: it is an `input` whose type is `password`, whatever role it carries, and the host drops a value for it even if the page sends one. At most 300 controls, 120-character names, 200-character values, 8 KiB of text and 24 KiB of JSON; when cut, the snapshot says so and the text ends with `… N more controls not shown`, or `… text cut at the size limit` when the JSON cap shortened the text. Text is what a person can read on the page, so it can contain anything visible.
- **Refused when**: no browser session — as `Status`. A page that does not answer within 10 seconds — `the page did not answer within 10 seconds` — `failed`. A reply that is empty or not JSON — `the page could not be read; take the page over or try again` — `failed`.

### `Screenshot`

- **Allowed when**: this thread's browser session is driven by its agent.
- **Shows**: the saved PNG path. The page's own pixels are captured through the page engine (`WebView::capture`), without Screen Recording permission; an offscreen window captures on macOS, while a page that is not on screen is unverified on Windows and Linux. `--path` writes there; omitting it writes `screenshots/browser-<thread id>-<millis>.png` under the data folder.
- **Refused when**: a page whose pixels cannot be captured — `failed`, `page pixels unavailable`. No browser session, an idle session after 30 minutes, or no window — as `Status`.

### `Goto`

- **Allowed when**: this thread's browser session is driven by its agent.
- **Changes**: loads another URL in the page, under the same address rule as `Open`, and waits for the new document. Old refs are gone.
- **Shows**: done.
- **Refused when**: an empty or non-web address — `invalid`. No browser session, or no window — as `Open` and `Status`.

### `Click`

- **Allowed when**: this thread's browser session is driven by its agent.
- **Changes**: focuses the control with that ref, then dispatches `pointerdown`, `mousedown`, `pointerup`, `mouseup` and `click`, all bubbling, cancelable and composed, so the page's default action runs. A `file` input is refused before any event, because a chooser would open on the person's desktop.
- **Shows**: done.
- **Refused when**: a ref that is not on the page — `ref N is not on the page; take a fresh snapshot` — `not-found`. A `file` input — `a page cannot choose a file; the person uploads it` — `invalid`. No browser session, or no window — as `Status`.

### `Hover`

- **Allowed when**: this thread's browser session is driven by its agent.
- **Changes**: locates the control with that ref and dispatches `pointerover`, `pointerenter` (not bubbling), `pointermove`, `mouseover`, `mouseenter` (not bubbling) and `mousemove` at the control's center, so hover menus and tooltips open.
- **Shows**: done.
- **Refused when**: a ref that is not on the page — `ref N is not on the page; take a fresh snapshot` — `not-found`. No browser session, or no window — as `Status`.

### `Fill`

- **Allowed when**: this thread's browser session is driven by its agent.
- **Changes**: focuses the control with that ref, then writes the text through the prototype's `value` setter and dispatches `input` and `change`; a `contenteditable` uses `insertText`. `--file -` reads the text from stdin, and `--file PATH` reads it from a file of at most 1 MiB; a password never appears in a result, an error or the snapshot. A password field may be filled. A page that throws during the write is reported as `the page refused the text`, without its message. A `file` input is refused before any event.
- **Shows**: done.
- **Refused when**: text and `--file` together — `pass the text or --file, not both` — `invalid`. A path sent over the socket in place of text — `send the text, not a path` — `invalid`. Text over 1 MiB or not UTF-8 — `invalid`. A dead ref — `not-found`. A `file` input — `invalid`. No browser session, or no window — as `Status`.

### `Type`

- **Allowed when**: this thread's browser session is driven by its agent.
- **Changes**: inserts the text into the focused control the way `Fill` writes one, at the cursor where the engine can, and does nothing when no control has focus. A page that throws during the write is reported as `the page refused the text`, without its message.
- **Shows**: done.
- **Refused when**: empty text — `text must not be empty` — `invalid`. Text over 1 MiB — `invalid`. No browser session, or no window — as `Status`.

### `Press`

- **Allowed when**: this thread's browser session is driven by its agent.
- **Changes**: dispatches `keydown`, `keypress` and `keyup` on the focused control with `key`, `code` and `keyCode` for `enter`, `escape`, `tab`, `space`, `backspace`, `delete`, `up`, `down`, `left`, `right`, `home`, `end`, `pageup`, `pagedown`, or one printable character. `Tab` moves focus. `Enter` presses a submit button when the form has one, else calls `requestSubmit` when the engine has it, else calls `submit`, which skips validation and the submit event; it does both only when neither the keydown nor keypress event was canceled, so a page that submits on Enter without canceling can submit twice. `Enter` on a link does nothing.
- **Shows**: done.
- **Refused when**: an empty key — `key must not be empty` — `invalid`. Any other name or more than one character — `invalid`, with the accepted names. No browser session, or no window — as `Status`.

### `Select`

- **Allowed when**: this thread's browser session is driven by its agent.
- **Changes**: chooses the `<select>` option whose value or label matches, then dispatches `input` and `change`.
- **Shows**: done.
- **Refused when**: no matching option — `invalid`, listing up to ten labels. A ref that is not a `<select>` — `invalid`. A dead ref — `not-found`. No browser session, or no window — as `Status`.

### `Scroll`

- **Allowed when**: this thread's browser session is driven by its agent.
- **Changes**: scrolls the page instantly by `dy` pixels, positive for down.
- **Shows**: done.
- **Refused when**: a value that is not a number — `invalid`. No browser session, or no window — as `Status`.

### `Wait`

- **Allowed when**: this thread's browser session is driven by its agent.
- **Changes**: waits until the condition holds on the target tab: `--text <substr>` waits until visible page text contains the substring, `--selector <css>` waits until the selector matches an element, both wait until both match, and neither waits until `document.readyState` is `complete` after two animation frames. Each poll's reply wait is capped at the remaining deadline. The timeout defaults to 10,000 ms and is capped at 30,000 ms, polling without blocking the UI thread; transient page errors during navigation are retried until the deadline.
- **Shows**: done.
- **Refused when**: an invalid CSS selector — `invalid CSS selector ...` — `invalid`. The deadline expires — `wait timed out after <ms> ms` — `failed`. The session ends or the page changes mid-wait — `the browser session ended` — `not-found`. No browser session, or no window — as `Status`.

### `Console`

- **Allowed when**: this thread's browser session is driven by its agent.
- **Shows**: the captured entries as `[level] message` lines, at most 200 entries of at most 2,000 characters each. `--clear` returns the entries and empties the buffer afterwards; navigation starts a fresh buffer.
- **Refused when**: no browser session, or no window — as `Status`. A page that does not answer within 10 seconds or a malformed reply — as `Snapshot`.

### `Eval`

- **Allowed when**: this thread's browser session is driven by its agent.
- **Shows**: the JavaScript expression's JSON-serialized result, up to 64 KiB; non-JSON values such as `undefined` serialize as `null`. `eval` is synchronous and does not await promises.
- **Refused when**: the snippet throws — `failed`, with the thrown message. The result is a Promise or thenable — `eval is synchronous and does not await promises; await the result or use a synchronous expression` — `failed`. A result over 64 KiB — `the result is over 64 KiB` — `failed`. No browser session, or no window — as `Status`.

### `Back`, `Forward`, `Reload`

- **Allowed when**: this thread's browser session is driven by its agent.
- **Changes**: moves through the page's history, or loads it again. `Reload` waits for the new document.
- **Shows**: done.
- **Refused when**: no browser session, or no window — as `Status`. The page could not run the history step — `failed`.

### `Close`

- **Allowed when**: this thread's browser session is driven by its agent.
- **Changes**: ends control and leaves the tabs as the person's, with the active tab's address in the address field. The drive is gone at once, so the next command is `not-found` while the page stays as the person's.
- **Shows**: done.
- **Refused when**: no browser session — `no browser session; run kg browser open <url> first` — `not-found`.

### `Tabs`

- **Allowed when**: this thread's browser session is driven by its agent.
- **Shows**: every tab in the Browser panel, each with its id, whether it is active, its url and its hostname title (`New tab` while empty).
- **Refused when**: no browser session, or no window — as `Status`.

### `TabNew`

- **Allowed when**: this thread's browser session is driven by its agent.
- **Changes**: opens a new empty Browser tab and selects it. With `--url <URL>`, it loads the URL under the same address rule as `Open` and waits for it; a failed open removes the new tab and leaves the active tab as it was. The new tab opens the Browser panel when the caller is the thread on screen.
- **Shows**: done.
- **Refused when**: an empty URL — `type a web address, such as example.com` — `invalid`. No browser session, or no window — as `Status`.

### `TabSelect`

- **Allowed when**: this thread's browser session is driven by its agent.
- **Changes**: selects the tab with this id as the active tab.
- **Shows**: done.
- **Refused when**: no tab with that id — `tab <id> does not exist` — `not-found`. No browser session, or no window — as `Status`.

### `TabClose`

- **Allowed when**: this thread's browser session is driven by its agent.
- **Changes**: closes the tab named by `--tab <id>`, or the active tab when it is omitted. Closing the active tab selects its next neighbor, or the previous one when it was last; closing the last tab resets the panel to one fresh empty tab.
- **Shows**: done.
- **Refused when**: no tab with that id — `tab <id> does not exist` — `not-found`. No browser session, or no window — as `Status`.

## Theme

The app starts on `night`, in system mode, so it follows the operating system's light or dark mode [book:themes]. A saved id is kept as saved; a window whose chosen theme is missing paints `night`, says that it is using Night Engraving until it returns, and marks that card in Appearance as active; a chosen file that breaks keeps its last good colors. Modes are `light`, `dark` and `system` [book:themes]. A theme without a `selection` color selects in its `accent`, drawn at the kit's 30% alpha, so the highlight differs from every fill it covers. A plugin does not add a theme; the manifest key is accepted and ignored [docs:self-extend]. Core stores the id and the mode; the window owns the files and the colors [docs:architecture].

### `Get`

- **Shows**: the selected theme id and mode [book:themes] [docs:look].

### `Set`

- **Allowed when**: the id is lowercase letters, digits, and dashes, and the mode is `light`, `dark` or `system` [book:themes] [docs:look]. `fjord`, `ember`, `grey` and `night` ship with the app [book:themes].
- **Changes**: selects that theme and mode for every open window [docs:look] [book:cli]. A custom theme is `<dataDir>/themes/<id>.json` [book:themes]. A well-formed id with no file yet stays selected; the window shows an error and uses the default palette for the mode [book:themes] [docs:look]. Saving a file updates the list; a missing or invalid selected file does the same and keeps the id [book:themes] [docs:look].
- **Refused when**: an id with any other character, a path, a dot, or traversal — `invalid` [docs:look] [op/]. A theme file whose name has a control or bidi mark — `invalid`.

## Keymap

Built-in shortcut overrides, and the keys of plugin commands, named `<plugin-id>:<command>` [book:cli]. The stored value is the file `<dataDir>/keymap.json`: `version` and `bindings`, one map per context (`window`, `review`, `review-tree`, `chat`, `sidebar`, `settings`, `picker`, `start`, `pages`, `saved-prompts`), with an action's chord or an empty string for no key [book:keys]. A binding without a context in an older file belongs to `window`; each action in the old `settings.keymap` row moves to its own action's context when the file is first written, and that row is then deleted, so deleting the file means the defaults rather than the old overrides. A file kagan cannot read is refused by the keymap ops and shown at the top of Settings → Keyboard, while the window starts with the defaults or keeps the last map it read; the file may be at most 64 KiB, because it is also read on a two-second timer. The file is read again within two seconds of a change, so an edit lands without a restart. On macOS the shortcut key is Command. On Windows and Linux a `secondary` chord is Control and Shift together and a `primary` chord is Control alone [book:window]. A window, new-thread, saved-prompt, sidebar, settings or picker shortcut's first chord must use the platform key, Alt, Control and Shift, or an F key, with Control alone on the keys a terminal reads as nothing: Tab, the backtick, the number row, comma, full stop, Page Up and Page Down. A plain key or any other bare Control key belongs to the program, and the command line refuses it as Settings does. A shortcut bound only inside a chat or a review, where the terminal is not listening, may be a plain key. A later chord of a key sequence may be a plain key, because the sequence is already pending. A key another action holds in the same context is refused with `conflict`; two actions in contexts that can hold the keyboard at once may share a key, the deeper one wins, and Settings says so on both rows, in the words the screen in front gets the key. A fixed system key such as Quit, Hide or the context-menu key belongs to no keymap row, so it is refused in every context, not only the window; a file that already holds one is not bound, and Settings names the fixed key on that row. While a two-key chord waits for its second key, its first key and an ellipsis show at the start of the activity strip. One data directory is one machine, so a saved chord is not stored per platform. `kg keymap set --platform` was removed as unused.

### `Get`

- **Shows**: the saved overrides under `bindings`, one map per context, and under `plugins` each enabled plugin command with its key, or null when it has none. Defaults, before an override, are NewThread `secondary-n`, StopThread `primary-.`, ArchiveThread `secondary-shift-backspace`, TogglePinned `secondary-shift-d`, OpenSettings `primary-,`, OpenUsage `secondary-alt-u` on macOS and `ctrl-shift-k u` on Windows and Linux, UseProjectFolder `secondary-alt-p` on macOS and `ctrl-shift-k p` on Windows and Linux, UseWorktreeFolder `secondary-alt-w` on macOS and `ctrl-shift-k w` on Windows and Linux, RetryBranches `secondary-alt-r` on macOS and `ctrl-shift-k r` on Windows and Linux, RetryPrograms `secondary-alt-l` on macOS and `ctrl-shift-k l` on Windows and Linux, ToggleCustomCommand `secondary-alt-c` on macOS and `ctrl-shift-k c` on Windows and Linux, PinSavedProgram `secondary-d` on macOS and `ctrl-shift-k d` on Windows and Linux, RenameSavedProgram `secondary-alt-e` on macOS and `ctrl-shift-k e` on Windows and Linux, DeleteSavedProgram `secondary-alt-backspace` on macOS and `ctrl-shift-k backspace` on Windows and Linux, SaveSavedProgram `secondary-alt-s` on macOS and `ctrl-shift-k s` on Windows and Linux, ThreadActions `secondary-shift-m`, ToggleSidebar `secondary-b`, ToggleRightSidebar `secondary-\`, AddProject `secondary-shift-a`, NextHunk `alt-]` on macOS and `f8` on Windows and Linux, PrevHunk `alt-[` on macOS and `shift-f8` on Windows and Linux, FindInDiff `primary-f`, NextMatch `primary-g`, PrevMatch `secondary-shift-g`, StartAgain `secondary-shift-s`, FocusSidebar `secondary-shift-l`, FocusTerminal `` ctrl-` ``, RestoreThread `secondary-shift-r`, UseBuiltInSidebar `secondary-alt-b` on macOS and `ctrl-shift-k b` on Windows and Linux, UseBuiltInReview `secondary-alt-v` on macOS and `ctrl-shift-k v` on Windows and Linux, UseBuiltInChat `secondary-alt-n` on macOS and `ctrl-shift-k n` on Windows and Linux, OpenCommandList `secondary-shift-p`, ShortcutSheet `secondary-/`, SearchThreads `secondary-shift-f`, OpenSavedPrompts `secondary-shift-i`, NewTerminal `secondary-t`, CloseTerminal `secondary-shift-w`, NextTerminal `secondary-shift-]` on macOS and `ctrl-pagedown` on Windows and Linux, PreviousTerminal `secondary-shift-[` on macOS and `ctrl-pageup` on Windows and Linux, and OpenLocalLink `secondary-alt-o` on macOS and `ctrl-shift-k o` on Windows and Linux [op/]. Bigger is `secondary-=` on macOS and `ctrl-shift-up` on Windows and Linux, Smaller `secondary--` on macOS and `ctrl-shift-down` on Windows and Linux, ActualSize `secondary-0`, NextThread `ctrl-tab`, PreviousThread `ctrl-shift-tab`, NextThreadNeedingYou `secondary-shift-j`, PreviousThreadNeedingYou `secondary-shift-k` on macOS and `ctrl-shift-h` on Windows and Linux, where the `Ctrl+Shift+K` prefix owns K, Thread1 through Thread9 `primary-1` through `primary-9`, SendReview `primary-enter`, SendChat `primary-enter`, RenameThread `f2`, and ToggleWrap `alt-z` [op/]. In the saved prompts context StarSavedPrompt is `secondary-d` on macOS and `ctrl-shift-k d` elsewhere, NewSavedPrompt `secondary-alt-n` or `ctrl-shift-k n`, DeleteSavedPrompt `secondary-alt-backspace` or `ctrl-shift-k backspace`, and SaveSavedPrompt `secondary-alt-s` or `ctrl-shift-k s`. The window also binds Quit `cmd-q` on macOS and `ctrl-shift-q` on Windows and Linux; Close `cmd-w`, Hide `cmd-h`, Hide Others `cmd-alt-h` and Minimize `cmd-m` are macOS only, because the system owns those window keys elsewhere. SaveDiagnostics, About, ShowAll, CheckForUpdates, NewTheme and OpenThemes have no default key; Settings and the book show them as Not set. Off macOS a `secondary` chord is bound as `ctrl-shift` plus the rest, a following `shift-` is already in that, and a `primary` chord as `ctrl` plus the rest. `ctrl-shift-alt` is never a default. A row may give macOS a chord of its own ("mac" in the table). A saved override is used as saved, and a `secondary` or `primary` in it is read by the rule above, in `keymap.json` and in `kg keymap set`; a plugin command's `key` in its manifest is read by that rule too. ShowHelp, NextFile and PrevFile were removed as unused. The command list came back as OpenCommandList.

### `Check`

- **Shows**: one line for every pair of built-in and fixed bindings in the same context whose keys overlap, the shorter key first, naming both; a key sequence overlaps another when one starts with the other, so `Ctrl+Shift+K` and `Ctrl+Shift+K D` collide. Two actions in contexts that can hold the keyboard at once are not a collision, because the deeper one wins; Settings shows the overlap as a warning on both rows. The fixed chords count as window bindings, so a shortcut saved on `Cmd+M` is reported. An empty key is no key and is left out; a saved key the machine cannot read counts as its default [op/].
- **Changes**: nothing. Exits non-zero when it finds a collision [op/].
- **Allowed when**: `--platform` names `mac`, `windows` or `linux`; without it the check uses this machine [op/] [book:cli].

### `Export`

- **Changes**: with a path, writes the keymap file there exactly as stored and reports the path; without one, prints the stored keymap as JSON [book:keys]. Plugin commands are not in the file, because a colleague's machine may not have the plugin; `Get` names them.

### `Import`

- **Changes**: replaces every saved binding from a keymap file, or from stdin with `-`, and returns one line per binding that changed, `action: old -> new` [book:keys]. A binding is validated as `Set` validates it, and it must sit in its action's own context. A key another action holds in the same context refuses the import with `conflict` unless `--force` is given, and a key a fixed system key owns refuses it even with `--force`; the file is checked as a whole before anything is saved.
- **Refused when**: no file, a file that is not a keymap, an unknown action, a plugin command, a terminal binding, a binding in the wrong context, or a bad chord — `invalid` [op/].

### `Reset`

- **Changes**: without a context, drops every saved binding and every saved key; with a context such as `review`, drops that context's bindings only. The defaults return [book:keys]. Settings → Keyboard offers Export…, Import…, Reset all, and a Reset for one context chosen in its row; Reset all drops built-in keys only, because a plugin command's key is stored with its plugin and is reset from its own row or with `kg keymap set <plugin-id>:<command> "" --reset`.

### `Set`

- **Allowed when**: the action is one of those defaults, or a command of an enabled plugin [op/] [book:cli].
- **Changes**: records the chord for this machine in the action's context, in the keymap file [book:cli]. A key may be one chord or two, such as `secondary-k secondary-n`; the second chord may be plain because the sequence is already pending [book:keys]. `--reset` drops the saved chord and uses the default key [book:cli]. A conflicting chord in the same context is not stored; the Op fails with `conflict` naming the other action [op/], so the window, the command line and MCP all see it. `--replace` gives the key to this action and leaves the other action with no key. A key equal to the action's own default is stored as no binding, so the default comes back and the row does not read as changed. A fixed system key cannot be replaced in any context. A plugin command's key is refused when it overlaps a window key or another plugin command's key [docs:plugin-api]. It is stored with that plugin and applies while the app is in front. Settings → Keyboard offers `Use ⌘N` after a refusal by another built-in and says `<key> would leave <action> with no key`; taking it leaves that shortcut with no key and the row says so, and for a plugin command it says to change or remove its key on that command's own row; a fixed system key says it keeps its key.
- **Refused when**: an unknown action, or a plugin that is not enabled or has no such command — `invalid` or `not-found` [op/]. An empty key, an unknown key name, or a first chord that is a plain key or a bare Control key the terminal program needs in a context that takes program keys — `invalid` [op/]. The command line needs a KEY unless `--reset` is given; clap refuses the rest [book:cli].

### `Remove`

- **Changes**: leaves the shortcut with no key, until it is set or reset. For a built-in, the saved mark is an empty key; `Get` shows it as an empty string, and `Set` with `--reset` brings the default back.
- **Shows**: in Settings → Keyboard, a removed built-in stays listed with a keycap that says Not set, which records a key when pressed; its `…` menu holds Reset to default, which saves `--reset`, and the `…` is drawn while the row has the keyboard or the pointer is on it.
- **Refused when**: an unknown action, or a plugin that is not enabled or has no such command — `invalid` [op/].

## Preference

Exactly these keys exist: `confirm-archive` [person 2026-10-08], `delete-archived` and `delete-archived-days`, `agent-integration`, `allow-native-subagents`, `default-acp-mode`, `notify`, `plugin-status`, `plugin-safe-mode`, `update-check`, `usage-limits`, `setup-guide`, `sidebar-order`, `sidebar-hide-empty-projects`, `sidebar-unread-first`, `sidebar-compact-rows`, `drawer-default-open`, `activity-strip-visible`, `terminal-font-size`, `branch-prefix`, `density`, `font-ui`, `font-terminal`, `terminal-copy-on-select`, `terminal-links-browser`, `chat-links-browser`, `review-viewed`, `rail-hidden`, `slot.threads`, `slot.review` and `slot.chat` (a plugin id, or `kagan` for the built-in; set from the window or with `kg plugin use`) [docs:plugin-api], and the layout of each window, `<window>.left-sidebar`, `<window>.left-width`, `<window>.right-width`, `<window>.review-wrap` and `<window>.review-split`, where `<window>` is a lowercase id such as `main`. The right panel is not a preference: its open state, chosen tab and opened plugin tabs belong to the shown thread, which starts closed, and the window keeps them for the session. `row-actions` and `footer` were removed as unused: the window never read them. `<window>.right-sidebar` is gone with the thread's own panel state, and the bare `right-sidebar` name was removed as unused. The dock layout is not a preference and not an `Op`; it is `{dataDir}/layout.json`. `predict` still loads and no longer hides hunks; it is not one of these keys. `preview` is written only into a preview's own data folder when it is made, and `kg preference` neither reads nor writes it.

### `Get`

- **Shows**: the stored value. An unset key returns null [person 2026-10-08]. The window treats an unset `confirm-archive` as `true`, so a parent asks about its child threads. The window treats an unset `terminal-copy-on-select` as on, and an unset `chat-links-browser` as on.
- **Refused when**: any other key — `invalid`, message `unknown preference <key>` [person 2026-10-08] [op/].

### `Set`

- **Changes**: stores the value when the shape matches [person 2026-10-08]. `confirm-archive` is a boolean [person 2026-10-08], and so are `agent-integration`, `allow-native-subagents`, `plugin-status`, and `plugin-safe-mode`. `plugin-safe-mode` set to `true` pauses every plugin: kagan discovers no contributions and loads or runs no plugin script, including `main.js` and `ui.status`, while every installed plugin keeps its grants, settings, stored skill list and data folder, no plugin skill is listed, and `slot.threads`, `slot.review` and `slot.chat` draw kagan's built-in views without changing their saved choices. Setting it back to `false` reactivates enabled plugins. Settings → Plugins always shows a Safe mode switch; when the preference is on the row says `Safe mode is on — plugins are paused`; `kg --safe-mode` starts kagan paused for that run and the row says to restart without it. `default-acp-mode` is a mode name up to 80 bytes (or empty) that is never a `ModeRisk` mode, and is clamped at session start. `notify` is one of `all`, `asks` or `off`, and any other value is refused. `agent-integration` set to `false` drops kagan's tools from claude (--mcp-config, --plugin-dir, --append-system-prompt-file, --disallowed-tools, and --session-id or --resume, so Start again does not resume the conversation), and a chat thread's session options with them (the `_meta` disallowed tools, the appended note, and the composed skills plugin), codex (--disable multi_agent, --disable multi_agent_v2, -c mcp_servers.kagan.*, and resume <id>), and pi (--skill and --append-system-prompt). Every program still gets the KG_ variables and PATH with kg's folder first, and the environment variables set under `## Env`. `notify` sets which events post a system notification for a thread that is not on screen: `all` (a turn ended, a question or approval waits, or a program failed or exited), `asks` (only a question or approval), or `off`. An unset `notify` counts as `all`. A thread's own level replaces it. `plugin-status` set to `false` hides every plugin item in the activity strip; an unset one counts as on, and a plugin can still be turned off in Plugins. `setup-guide` is a boolean; `false` hides the setup guide on the empty window, and an unset one counts as shown. `update-check` is a boolean; an unset one counts as off, and on runs the automatic update check at launch and then daily. `terminal-font-size` is an integer from 9 to 24. `branch-prefix` is a string that is empty, or up to 40 bytes ending in `/` or `-` that is a valid git branch start and does not begin with `refs/`, such as `feat/`; kagan puts it in front of a branch name it makes, not in front of one you type. `terminal-copy-on-select` is a boolean; an unset one counts as on, and `false` leaves the clipboard alone in the terminal and in the chat box. `terminal-links-browser` is a boolean and an unset one counts as off. `chat-links-browser` is a boolean and an unset one counts as on: a clicked web link in a chat opens in the Browser tab when on, and in the system browser when off; non-web schemes such as `mailto:` still go to the system browser and blocked schemes stay blocked. `density` is `compact`, `default` or `roomy`; any other value is refused. `sidebar-order` is `current` or `attention`; any other value is refused. `sidebar-hide-empty-projects`, `sidebar-unread-first`, `sidebar-compact-rows`, `drawer-default-open` and `activity-strip-visible` are booleans. `sidebar-compact-rows` draws sidebar thread rows at the theme's control height instead of its row height; an unset one counts as off. `drawer-default-open` is the drawer starting state for a thread; an unset one counts as off, and changing it sets the shown thread's drawer to the new value. `activity-strip-visible` hides the whole list foot activity strip when off; an unset one counts as on. `font-ui` and `font-terminal` are family names of up to 80 bytes, or empty for the theme's own font; a name the system does not have falls back to Inter and JetBrains Mono when drawn. `<window>.review-wrap` is a boolean that wraps long lines in the review. `<window>.review-split` is a boolean that draws the review side by side, old on the left and new on the right; it defaults off, and a pane too narrow for two columns draws inline while keeping the choice. `<window>.left-width` is a number of pixels from 200 to 420, and `<window>.right-width` from 240 to 3840; a number outside its range is refused, not clamped. The right sidebar can be dragged wider until the center is 480 pixels wide; with less room than its saved width it is drawn narrower and keeps the saved width, and it hides only below 240 pixels of room. While a divider is held, the window does not re-fit the sidebars: the width the drag is setting is never taken back by a saved width or by the room, and the frame after the release re-fits the sidebars to the window at the width the person left. `review-viewed` is a map from a reviewed file's path to the revision marked as viewed. `delete-archived` is a boolean and an unset one counts as off: when it is on, the one-second maintenance pass deletes a thread archived longer than `delete-archived-days`, together with its lifecycle dependents, and never one in a personal folder the pass would destroy, which stays archived, or one whose delete would leave a worktree whose removal was refused, which also stays archived. The pass rewrites nothing: the pages it frees are reused by new history, so the file stops growing, and `DeleteArchived` is the one way to shrink it. `delete-archived-days` is a whole number of days from 1 to 3650, and 30 when unset.
- **Refused when**: any other key — `invalid`, message `unknown preference <key>` [person 2026-10-08] [op/]. A wrong shape — `invalid` [person 2026-10-08] [op/].

`rail-hidden` is a list of plugin ids, and its set is `hide` or `show` under `### Rail`. A value that is not a list of plugin ids is refused — `invalid`.

The sidebar list reads `sidebar-order`, `sidebar-hide-empty-projects` and `sidebar-unread-first`. Unset, `sidebar-order` is `current` (newest thread first) and the two flags are off. `attention` orders by attention, newest first. Pinned threads stay first either way. Unread first places unread threads after the pinned ones and before the rest. A read parent keeps its place, so an unread child under it stays under it. A project with no visible thread is left out when hide empty projects is on, except the chosen project and the project whose page is open. Archived and hidden threads stay out of the list [CONTEXT].

A layout preset is a person-only JSON file in `{dataDir}/layouts/<id>.json`. The Settings → Appearance Layout preset row lists `Built-in` and the valid files by id in its menu, checks the one in force, shows the chosen file's `name` or `Built-in`, and applies a preset only when a person chooses it; `Reset to built-in` applies the default preset and is off while `Built-in` is in force, and `Open layouts folder` makes and opens `{dataDir}/layouts`. Applying a preset sets the same preference keys: `main.left-sidebar`, `main.left-width`, `main.right-width`, `sidebar-compact-rows`, `drawer-default-open`, `activity-strip-visible`, `plugin-status`, `density` (`comfortable` is the `default` preference value, `spacious` is `roomy`) and `slot.threads`, `slot.review` and `slot.chat`. A slot whose named plugin is not installed or does not offer that slot becomes `kagan`; installing a plugin never changes a slot or applies a preset. A file with unknown fields, a bad value or bad JSON is skipped with a diagnostic and named in the row's note, and never stops the window. Sidebar widths from a file clamp to 200 to 420 and drawer widths to 240 to 3840; the built-in defaults are an open 256-point sidebar without compact rows, a closed 280-point drawer, a visible activity strip with plugin status on, comfortable density and `kagan` in every slot.

## Agent rules

The agent rules are text a thread's program is told when it starts: the global file `<dataDir>/instructions.md`, and a project's `<project>/.kagan/instructions.md`. Each file holds at most 16 KiB (16,384 bytes). A control character other than a line break (LF or CRLF) or a tab is refused — `invalid`. They reach `claude`, `codex` and `pi`, not `kimi` or `opencode` [docs:self-extend].

### `Get`

- **Shows**: the file's text as it is on disk, at most 1 MiB. A missing file shows nothing.
- **Refused when**: an unknown project — `not-found` [op/]. A file that cannot be read, or is not UTF-8 — `invalid`. Only a missing file is empty, so a failed read never looks like an empty rules file.

### `Set`

- **Changes**: writes the file and creates its folder. The text comes from the argument, or from `--file` (`-` for stdin) [book:cli].
- **Refused when**: more than 16 KiB — `invalid`, and nothing is written. No text — `invalid`. An unknown project — `not-found` [op/]. A project whose folder is gone — `invalid`, and no folder is made. The window sends the text it last read, and the file holds other text now — `changed`, and nothing is written.
- **Writes**: through a temp file renamed into place, so a start never reads half a file.
- **Applies**: a start reads the files then. A running thread keeps the text it started with. Codex's `kg mcp` server reads them when it lists tools.

### `Clear`

- **Changes**: deletes the file. Clearing a missing file succeeds.
- **Refused when**: an unknown project — `not-found` [op/]. The window's text no longer matches the file — `changed`, and the file stays.

## Config

Plugin settings, reached as `kg plugin config <id> get|set|clear` [docs:plugin-api] [book:cli]. Setting types are string, boolean, number, select, folder, project, secret, and provider [docs:plugin-api]. A number is a finite JSON number. A provider setting is left out of the settings read. A thread a plugin starts names its program in `spawn` [docs:plugin-api].

### `Get`

- **Shows**: the setting value [book:cli]. A provider setting is left out of the plugin's settings read [docs:plugin-api]. A secret setting shows `"set"` or `null`, never its text, to every caller. A project setting shows the stored id even when that project was later removed.
- **Refused when**: a key the manifest does not declare — `invalid` [docs:plugin-api] [op/].

### `Set`

- **Allowed when**: the key is one the manifest declares [docs:plugin-api]. A folder value is approved by a person on the calling thread [book:cli] [docs:plugin-api]. A project value names a live project.
- **Changes**: stores the value [book:cli]. A folder setting is granted read-only [docs:plugin-api]. `kg` reads a value left off the command line from a prompt that does not show it, or from stdin, as text [book:cli]. A secret goes to the system keychain, or to a file only the person can read with a warning, never the database.
- **Refused when**: the person declines a folder — `failed` [book:plugins] [op/]. A value of the wrong type — `invalid` [op/]. No value — `invalid` [op/]. A secret that is empty, more than one line, or over 1024 bytes — `invalid`, and the message does not repeat it. A project id that is not a live project — `invalid`.

### `Clear`

- **Allowed when**: the key is a secret setting the manifest declares, or a project setting.
- **Changes**: forgets the secret, or unsets the project; the plugin's settings read shows `null`.
- **Refused when**: any other setting — `invalid` [op/].

## Window

The macOS menu bar. These shortcuts are not keymap overrides. Quit asks when a program is running.

### `About`

- **Allowed when**: always. The `kagan` door at the foot's left runs it from its menu, and the same menu runs `SettingsOp::Open` for Settings….
- **Shows**: its own window with the app icon, kagan, `Version 0.18.0`, a tagline, a `Copy diagnostics` control, the GitHub, Docs, License and Acknowledgements links, and the copyright centred in 11 px muted, broken after `(MakerX).` so no word is left alone on a line. The short commit of the build is in the version's tooltip and in what `Copy diagnostics` copies, never in the version line. A second About focuses the open window. Escape, Cmd+W, or a click in another window closes it [docs:look].

### `NotifyOp::Test`

- **Allowed when**: always [book:cli].
- **Changes**: posts one test system notification, even when `notify` is `off`.

### `SettingsOp::Open` and `SettingsOp::Plugins`

- **Allowed when**: always.
- **Changes**: `Open` shows Settings with the section it last showed, General on the first open. `Plugins` shows Settings with Plugins selected, and Plugins is where plugins are managed. Neither takes a section name; search finds any row, a row whose title holds the word comes before one that holds it only in a note or a key, the word Plugins lists the plugin sections the sidebar heads with it, and a result scrolls the matched row into view and marks it for a moment. Closing Settings returns to the page it covered, a thread, Automations, Skills, Archived, a project or a plugin page, instead of the empty work under it. The General page's Default program row is a door: it opens the shown thread's project page, where the program is chosen, and says nothing when there is no project.
- **Shows**: the settings list on the left and the chosen section on the right.

### `SettingsOp::Project`

- **Allowed when**: the id is a live project [op/].
- **Changes**: shows that project's page, with its environment variables, its default program and its agent rules, opening the window if it is closed. Escape or Close leaves the page. The sidebar's "Project settings…" menu item sends this op. The project's menu also has `Automations…`, which sends `AutomationOp::Open` with the project and opens the automations page with a new automation's empty sentence for it. There is no section argument and the page no longer shows automations.
- **Refused when**: a missing id — `not-found` [op/].

### `Hide`, `HideOthers`, `ShowAll`

- **Changes**: hides kagan, hides the other applications, or shows them [docs:look].

### `Quit`

- **Changes**: quits at once when nothing is running. When a program is running, the menu, Cmd+Q, and the Dock ask once. Quit ends every running program. Cancel leaves them. There is no setting to skip the question. `kg window quit` does not ask. The question says the programs will stop and resume when kagan opens again. The next open starts a thread again when it was still running. A thread left stopping, because the person had asked it to stop, is marked failed with "kagan quit while the program was running".
- **Shows**: the app exits [docs:look].

### `Minimize`, `Zoom`

- **Changes**: minimizes or zooms the window [docs:look].

### `Close`

- **Changes**: closes the window. On macOS programs keep running [docs:look], and clicking the Dock icon opens the window again. On Windows and Linux, closing the last window quits kagan as `Quit` does, without the question, once the programs have stopped and their threads are kept to resume. The title-bar button and Alt+F4 do the same as this action. An app the CLI started headless also quits once a window it opened is closed; an app that never opened a window is not affected.

### `NextThread`, `PreviousThread`, `Thread`, `NextThreadNeedingYou`, `PreviousThreadNeedingYou`, `FocusTerminal`

- **Changes**: `NextThread` and `PreviousThread` open the next or previous visible thread, wrapping, and focus its terminal; `Thread` opens the Nth. The attention pair walks the threads that need you in attention order, oldest first, with the shown thread in the list, and wraps both ways, so a key always has somewhere to go. `FocusTerminal` leaves Settings, a review or a page first, then focuses the centre: the shown thread's terminal, or a chat's prompt, or a waiting question's card while one is open; with no thread open it says `Open a thread first.` `FocusSidebar` walks the sidebar, the centre and the right panel's selected tab in turn, and lands on the sidebar from anywhere else; a waiting question's card is the centre step, so the panels stay reachable.
- **Shows**: the thread, with the keyboard in its terminal.

### `CommandList`, `ShortcutSheet`, `SearchThreads`, `SavedPrompts`

- **Changes**: opens the window when it is closed, and shows the command list, the shortcut sheet, the list on thread search, or the list of saved prompts. When the list is open, each switches it to its own view. The shortcut sheet is read-only: Escape closes it and runs nothing, and Enter on a highlighted row does the same.
- **Shows**: every window command and each enabled plugin's commands, grouped, with the effective key from the shortcut table even where that row's own context has no focus, so a chat's Escape and the attention pair show their keys. The command list is one of its own rows, and its footer prints its key. A command that cannot run there is greyed with its reason, and its key still shows because the reason is not a key. The four saved-prompt commands read `Open Saved prompts first.` because they run only in that list. Enter runs it from there; Escape or a click outside closes the list and gives the keyboard back. Each plugin door is also one `Open <title>` row under that plugin's group. The shortcut sheet shows every shortcut with a key, grouped by where it applies, then the fixed system keys; a row with no key is left out, and typing narrows it by name or key. Thread search shows the same rows as `kg thread search --archived`, under Threads and Archived, and an empty query lists every thread, newest first, with no snippet; Enter opens the thread at the matched line. Saved prompts lists the same rows as `SavedPromptOp::Search`, starred first. The field searches title and body. Enter sends the selected body into the shown thread and closes the list, or stays open and shows the refusal. The row's `…` menu holds Star or Unstar, Edit and Delete, each with its key; a starred title keeps a star in a 16-point slot. The New saved prompt button sits in the layer's header and opens the draft inside the same card: a back control, labelled Title and Text, and Cancel and Save at the right. Enter in the Text makes a new line and cmd-Enter (Ctrl-Enter off macOS) saves, the same key as Send in the composer; Escape unwinds the row menu, then the draft, then the list.

### `FocusNextSection`, `FocusPreviousSection`

- **Allowed when**: a window is open.
- **Changes**: moves the keyboard to the next or previous named section in the order sidebar, center, right panels. It never lands on a title-bar control, and when the right panel is hidden it opens it first. In Settings it moves to the section list, because Settings covers the window. F6 runs `FocusNextSection` and Shift+F6 runs `FocusPreviousSection`.
- **Shows**: the shown thread's row in the sidebar, the center's own control: for a terminal thread its page header's thread menu or Restore (the terminal follows on Tab), a chat's prompt, the review's patch, a page's Close, the archived search, the skills search, a project page's Close, or the new-thread form's Title, or the selected right tab's header. The list, its tail rows and the foot's doors count as the sidebar, so F6 leaves them for the center rather than the list. A section that has nothing to focus moves on to the next one: the empty window's center has no control and its right panel is not opened when it would hold nothing, so the walk stays where it can land. Every Tab stop on the chat composer and the Skills page reports the control it lands on, so Tab never ends on an unnamed control.

## Activity strip

The strip is the host's. Its one `Op` is `WindowOp::ToggleActivityLog`; the rest the window reads from state it already has. A plugin adds one approved status item to it, which may be a button that runs one of its declared commands.


- **Shows**: at rest, nothing above the foot's hairline. While a program is busy with a reply, one 11 px line in the foot of the thread list says `1 working` or `N working` in `muted_foreground`, and it opens the log. A thread other than the one on screen that is unread or asking is named and counted by the list's banner, not here. `Update available` when a check found a newer kagan that Not now has not put off; `Waiting to install <name>` while a plugin install runs, naming the plugin's folder or an index name rather than its path (a `git:` source reads `Waiting to install a plugin`), with the whole source in the tooltip [CONTEXT] (the rule is look.md's List foot). The foot draws at most four plugin items in plugin-id order, one per plugin whose manifest declares `ui.status` and whose `setStatus` sets a line: its declared icon when present in `muted_foreground`, the approved title in `muted_foreground`, then the text in the tone's color, all `type_caption`, shortened with an ellipsis and bounded to about 200 px. They show while the `plugin-status` preference is on and the window is at least 720 px wide; a narrower window keeps the host summary and hides them. The working line opens the log; `Update available`, `Waiting to install <name>` and a plugin item that names a command are buttons; a click elsewhere on the foot does nothing. The log toggle is the `Op` `WindowOp::ToggleActivityLog`, bound to Cmd+Shift+Y, which opens or closes the log at any time, whether or not a program is busy. It draws only what the workspace, the attention list, the updater, the plugin host and the plugin strip entity already report.
- **Changes**: `ToggleActivityLog`, from its button or Cmd+Shift+Y, opens the last rows of an in-memory log as a 360-point popover above the foot, newest first and flat, eight 28-point rows then a scroll: a mark, the thread's title, what happened in `muted_foreground`, and the event's age in 11 px mono at the right. The log holds typed events, so a turn starting has no value and cannot appear; a row says `Finished`, `Stopped`, `Needs you`, `Failed: exit 1` or another reason, or `Installed <name>` when an install ends, and the host's own pause and command lines follow the same shape. Enter opens the row's thread, the footer's `Clear` empties the log, the same key or the button closes it, and Escape closes it and gives the keyboard back where it came from. The log opens with nothing busy too, and the foot keeps its line as the log's anchor, with `Nothing has happened yet.` in an empty log; a working count that reaches 0 does not close it, so only the key, Escape, a row pick or a click outside does. The needs-you button runs `NextThreadNeedingYou`; the shown thread is not counted, though the action can land on it. `Update available`, or `Update ready` once a download waits, opens the update card for this install; `Waiting to install <name>` opens Settings → Plugins. Each of these, and the log button, is its own Tab stop. A status item with a command is a button that runs that command; one without takes no click or focus. It keeps 100 rows in memory and saves none. It never takes the keyboard on its own.

- **Refused when**: nothing. A panel placed `bottom` stays refused, and a plugin gets one text item, not a drawn strip.

## Update

Finds a newer kagan on the GitHub releases page. Installing is not an `Op`: only the person installs, from the window. On Windows the installer starts only after kagan's process has ended, through a hidden waiter, and `/R` opens kagan again for Restart and install.

### `Check`

- **Allowed when**: always, whatever `update-check` says. The kagan menu's Check for Updates…, the command list, and Settings → Updates run it.
- **Changes**: reads `releases/latest/download/update.json` once, and only after `update.json.sig` matches kagan's key. A newer version that is not a pre-release becomes the offered update; an equal, older or pre-release version reads as current. A signed `notes_markdown` in the manifest joins the offered state and is cached in the settings table for the offered version. Checks and downloads use the system proxy through `curl`, and a missing `curl` says `kagan needs curl to reach HTTPS; install curl`. Checks and downloads wait off GPUI's shared background workers, so a slow server does not delay other background work.
- **Shows**: what `Status` shows after the check.
- **Refused when**: the list cannot be read or parsed — `failed`, and the state says why.

### `Status`

- **Shows**: the running version, how this copy was installed (`app`, `homebrew`, `installer`, `app-image` or `other`), whether the automatic check is on, and the state: `unchecked`, `checking`, `current`, `available` with the version, release notes URL and signed `notesMarkdown` when present, `downloading`, `ready` (downloaded and checked; with `at_quit` it installs when kagan quits, and it carries the same notes and `notesMarkdown`), or `failed` with the reason.

### Update card

The activity strip's update control and Settings → Updates' Review update button open a centred 460-point modal for the offered update. Its header says `kagan <version> is available` or `kagan <version> is ready to install`, the subtitle says `v<current> → v<version> · Signed release notes` when markdown is present and `v<current> → v<version>` otherwise, and a pill says `Update available` or `Update ready`. The scrollable body shows the signed markdown notes (or a fallback sentence with a link to GitHub) and, for a copy that replaces itself while programs run, a warning banner with the quit consequence. The footer keeps a `Full release notes ↗` link on the left and, on the right, `Not now` (which hides the offered version), `At quit` while a self-replacing copy is not already set to install on quit, and the install action: `Restart & install` for `app`, `installer` and `app-image`, `Copy brew command` for `homebrew`, or `Full release notes` otherwise. Escape closes the card without hiding the offer.

### What's New

When kagan starts a version whose signed notes are cached from an earlier update check and that version has not been dismissed, it opens a centred 460-point `What's new in <version>` modal once, with the `Just installed` badge, signed notes, and a `Full release notes ↗` link. `Got it` or Escape closes it and marks that version as seen; a fresh install, missing or empty notes, or an already seen version opens nothing. The Help menu's `What's New` (and the `WhatsNew` action) opens the same modal; without cached notes its subtitle says `Release notes on GitHub` and its body links to the release page.

## Usage

- **Shows**: for each signed-in provider, its email, plan, and windows with percent and the time to reset. Claude: kagan runs the installed `claude` for a moment to ask your usage, with the stream-json control requests `initialize` and `get_usage`; kagan never reads the CLI's sign-in. Codex: kagan reads Codex's sign-in file and asks chatgpt.com. Antigravity: when `agy` is installed on the login `PATH` or in `~/.local/bin`, kagan runs `agy usage --json` with a ten-second limit and shows each model group's 5-hour and weekly used percent and reset time, or Signed out with a door that runs `agy login`; when `agy` is not installed, no Antigravity section is shown. Nothing is saved. The plan and email come from those replies. `kg usage show` prints the same readings as text, or JSON with `--json`. Codex and Claude usage requests use the system proxy through `curl`.
- **Changes**: `refresh` asks each provider again now, but never sooner than thirty seconds after the last request, so repeated clicks make one request. After a 429 or a 5xx, requests wait one minute, then five. `show` asks again only when the last answer is over two minutes old, and obeys the same waits. Provider reads wait off GPUI's shared background workers, so a slow reply does not delay other background work.
- **Allowed when**: always. The reads happen only while `usage-limits` is on, which is the default. Starting kagan starts no `claude` and makes no request. A Claude read starts `claude` when the popup opens, on Refresh, or on `kg usage show`. A `claude` that does not answer within twenty seconds is stopped and shows "Claude did not answer in time."
- **Off**: while the `usage-limits` preference is off (turn it off with `kg preference set usage-limits false`), `show` and `refresh` answer `enabled: false` with no accounts, read no file, make no request, and the sidebar draws no button. Saving the preference off drops the readings from memory at once.
- **Refused when**: nothing. A provider with no sign-in file has no account, and a provider that answers with an error shows that error, never 0%.
- **Button**: the usage control above the list's hairline opens a popup with an All tab and one tab per signed-in provider. A stale reading shows "Couldn't refresh. Showing last update." and Retry. The popup refreshes every two minutes while it is open, and the shortcut is `secondary-alt-u`.

## Status, Guide, Open, Sidebar

### `Status`

- **Shows**: the current thread, project, and environment when passed or taken from the environment, plus the `kg` path, the data directory, and warnings such as a plugin that failed to load or is outdated (`plugin <id>: outdated: <sentence>`) [book:cli] [docs:self-extend].
- **Refused when**: a thread id that is empty or contains a character other than an ASCII letter, digit, `_`, or `-` — `invalid` [op/]. A missing thread — `not-found` [op/].

### `Guide`

- **Shows**: the concepts, and one chapter when named [book:cli] [op/]. The text ships in the binary [docs:self-extend]. Chapters are threads, projects, environments, plugins, skills, ui, customize, and json [op/] [book:cli]. `customize` names where each look, key, preference, agent rule and skill folder lives; the bundled `kg-customize` skill points to it.
- **Refused when**: an unknown chapter — `invalid` [op/].

### `Open`

- **Changes**: asks the app to open a native window in the already running process [book:cli] [docs:architecture]. With no process, `kg` starts one [docs:architecture]. The app subscribes for this before plugins start, and keeps that subscription with no window open [docs:architecture].
- **Shows**: a window [book:start].

### `Sidebar`

- **Shows**: projects, sections, and the threads the sidebar shows [book:cli] [docs:plugin-api]. It omits archived threads [docs:look] and hidden threads [CONTEXT].
- **Refused when**: nothing in the sources.

### `kg host`

- **Changes**: `kg host run [--listen <port>]` runs the headless host on the local socket, and with `--listen <port>` also serves the version 1 protocol on `127.0.0.1:<port>` (port `0` picks a free port and the bound address is logged) after creating `<data>/host.token` when missing. `kg host install [--listen <port>]` writes and loads the user-level service: on macOS `~/Library/LaunchAgents/sh.kagan.host.plist` with `launchctl bootout` when already loaded and `launchctl bootstrap gui/<uid>`, on Linux `$XDG_CONFIG_HOME/systemd/user/kagan-host.service` (or `~/.config/systemd/user/kagan-host.service`) with `systemctl --user daemon-reload` and `systemctl --user enable --now kagan-host.service`, and on Windows the `KaganHost` `schtasks` task at `ONLOGON`. `kg host uninstall` stops and removes the service unit or task. `kg host start` and `kg host stop` start and stop the installed service.
- **Shows**: `kg host status` reports whether the local socket answers, whether the service unit exists, the socket path, whether `<data>/host.token` exists, and the data folder, in text or with `--json` as `running`, `serviceInstalled`, `serviceUnit`, `socket`, `token`, `dataDir`; it never prints the token. `kg host token [--rotate]` prints the existing 64-hex-character `<data>/host.token`, creating it when missing; `--rotate` atomically replaces it with a new token (mode `0600` on Unix) and prints the new token.

## Cross-Op rules

- `--connect <target>` sends a CLI command to the local socket named by `<target>`, or to a loopback TCP host at `127.0.0.1:<port>` over the version 1 protocol as the `cli` role, reading the token from `KG_HOST_TOKEN` or `<data>/host.token`. A non-loopback TCP target is refused with `invalid`. Without `--connect`, `kg` uses the local socket and starts a headless app as before.

- A local socket connection whose first line is `ClientHello` with `protocol: 1` replies `ServerHello` and speaks the version 1 framed session: `Dispatch` is multiplexed by id and answered with `Reply` (and `Waiting` while it waits for the person); `Subscribe` and `Unsubscribe` keep a topic set, `Subscribe` starts with a `Snapshot` from the shared workspace snapshot, and matching events arrive as `Event`s with `ScreenDirty` coalesced per thread at most 30 times a second; `Grid` returns the on-demand `GridSnapshot`; `UiDriverReply` from the `ui` role goes to the host, and the host subscribes to events before sending `ServerHello`. A closed session stops reading frames at once. `kg` uses the same version 1 session on the local socket and over `--connect`. A first line that is not `ClientHello` is refused with `invalid` and the connection closes.
- `PersonAnswer` over the version 1 session is refused with `invalid` unless `ClientHello.role` is `ui`; answering is still never an `Op`.
- `KG_HOST_PORT` or `kg host run --listen <port>` opts into a version 1 TCP listener bound only to `127.0.0.1:<port>`. It creates `<data>/host.token` with 32 random bytes as 64 hex characters (mode `0600` on Unix) and refuses a `ClientHello` whose `token` does not match in constant time.
- A client whose bounded outbound frame queue fills is disconnected instead of blocking the host, a dispatch worker, or a thread's terminal.
- `KG_SOCKET` names the socket. When it is unset and `KG_DATA_DIR` is set, that folder is made absolute and the socket follows it: `<data>/kg.sock` on macOS and Linux, or `/tmp/kagan-<sha256>/kg.sock` when that path does not fit a local socket. The `/tmp` folder must be mode `0700`, owned by this user, and not a symlink, or the connection is refused. Any other folder a named socket sits in must be mode `0700`, owned by this user, and not a symlink, and the app drops connections from another user, so a named socket stays this user's own. On Windows the pipe name is derived from the absolute folder. A file that is not a socket is not removed. It is not the default socket of the app that uses `~/.kagan` [book:data]. `KG_SOCKET` still overrides. With both unset, the socket stays the platform default.
- Only a person answers a pending question. Answering is not an `Op`. `kg ui` cannot answer, and synthetic `kg ui` cannot answer. A plugin cannot answer either. An answer removes the pending row and writes `answered`. Deleting the row is not an answer [docs:plugin-api]. Every answer appends `answered` with the interaction's title, the chosen option, and the field values when the question declared fields. That is the trace of an approval on the thread [docs:architecture] [event.rs]. A `kg` command waiting on a person writes the question's text to stderr with control characters removed, turning newlines and tabs into spaces so the title and body do not run together.
- Archive, unarchive, and stop never ask [docs:architecture] [docs:plugin-api].
- The database is the truth for thread rows and the event log [docs:architecture].
- Opening the app starts again a thread that was still running. A turn, and the tool calls it ran, that a quit left open are closed as `interrupted` at that open, before the program starts again, so the thread never claims a turn no agent owns; the closing events carry the time of the thread's last event, so the hours kagan was closed are not counted as work, and the child's parent gets a notice. A thread this open also fails, such as an archived one it found running, has its turn closed the same way and gets its failure notice alone. The thread's `updatedAt` is the time of its newest event or status change, never earlier, so a watcher reads a log that went quiet [record.rs]. A thread left stopping, with no quit mark to resume it, is marked failed with "kagan quit while the program was running". An archived thread left running is marked failed the same way, and a thread left starting whose folder is not ready is marked failed with "kagan stopped while the thread was starting". Archive and environment-removal deadlines resume [docs:architecture].
- A live thread appends a user message when `Send` submits a line. It does not append a message from the screen [docs:architecture].
- A restart drops standalone approvals, because their responders are gone [docs:architecture]. A question with no window open waits until a person answers; it does not time out.
- Stopping a thread that is still starting leaves it idle. Stopping a running thread marks it `stopping`; once the program has ended it records `stopped` and `idle` and goes idle, with no attention. A program that exits 0 records `exited` and `idle`. Any other exit records `exited` and `failed`, leaves the thread in `error`, and writes no `idle`. A turn ends when the program's own hook says so, when its spinner goes plain, when a known agent with no hook shows no change in its visible text for 15 seconds, when a hook-run turn is silent for 120 seconds, or when the program ends. Stopping during an open turn records `turn.ended` with `interrupted` beside `stopped` and `idle`.
- A child left running that cannot be started again, and an archived child left running, appends a notice on its sidebar parent. A child whose turn a quit left open gets one too when the next open closes it; it is not a failure notice, unless that open also fails the child, which sends its failure notice alone, and the resumed child does not become unread. A thread that resumes, and a thread left stopping, stay quiet otherwise. The lifecycle owner gets no copy.
- A child with a parent, not started with `--quiet`, sends its parent one short `[kagan]` message in the parent's own conversation when its turn ends, it asks the person a question, its turn or its program fails, or its program exits; a turn that ends `failed`, which is how a chat agent reports a usage limit or an auth error, is one of these, and also posts the person's `failed` system notification. The message names the child in its title's plain words, cut at 40 characters, says what happened (the question's title or the agent's own error included), and names `kg thread events <id> --kind message --limit 20 --order desc` to read more: the child's last replies alone, never the whole log with its tool output, because every later turn of the parent pays for what it read once. Children whose ends land within two seconds come as one message, each child its own paragraph so the transcript does not fuse them. A terminal parent has no conversation, so it is typed one line instead and presses Enter, on the timing below. A stop the person asked for, and the stop's own end, send nothing. A chat parent's message that lands while its turn runs waits in its queue, so a reply it is writing is not cut off; a terminal parent's line waits until it is idle, the person has not typed into it for 1.5 seconds after Enter, and 30 seconds after the last key of a line they have not sent, and several waiting lines go as one message. A `wait` or `wait-event` on that child that returns its end drops the line or message queued for it, so the parent is not told twice; a wait that returns `not-busy` or `timeout` reports no end and drops nothing. A parent whose program has ended is sent nothing. A failed turn's error names its kind (`quota`, `auth`, `transport`, or `provider`) with the retry wait the agent gave, so a parent sees a quota failure at once instead of retrying a dead thread.
- Parent is sidebar nesting, and archiving a parent archives the threads nested under it. The lifecycle owner is set at creation and is not changed later. Archiving or deleting the owner does the same to its dependents [CONTEXT].
- Attention moves when a thread goes to error or raises a question. Going from busy to waiting or exiting successfully sets done instead. Opening the thread marks it read. Unread is not raised on every agent message. Other threads' status shows in the sidebar as it changes. The title bar does not count them.
- No file is marked as the agent's. `file.changed` and `file.read` have no producer.
- One 10 second grace covers archive and managed-environment removal. Both deadlines persist across a restart.
- Removal deletes only folders kagan created. A worktree is removed only after the grace. A personal folder is removed only by Delete, after a person approves a question naming the folder, and never while another thread, project or environment is in or on it. A project checkout is never removed.
- A dirty worktree is never force-removed. The exception is a folder that `git worktree add` itself failed to create, which never became a ready environment. A refused removal names the files git would keep. `kg environment remove` tries again after they are committed, deleted, or git-ignored.
- A hidden thread stays reachable by id. Delete still asks.
- Two skills with the same name in one source are both dropped. A higher source overrides a lower one: bundled, plugin, user, project.
- A plugin's thread record omits the program line. Its `agent` is only the command name of a known agent with a bundled mark, and `agentMark` that mark's path, else both are null. A thread it starts names the program in `spawn` [docs:plugin-api].
- Built-in thread commands include `stop` and `archive` [docs:architecture].
- Every `kg` command takes `--json`. A failure prints `{ "error": { "kind", "message" } }` and exits non-zero. The kinds are `not-found`, `invalid`, and `failed` [docs:self-extend] [book:cli].
- A command word its group does not have names the command that does, when a plain verb stands in for one: `kg thread show` and `kg environment list` each print `did you mean …` after the usage block. A word with no such stand-in is still only refused.
- Dropping the caller's task does not cancel an operation that was accepted [docs:architecture].
- An attachment embeds up to 1 MiB. A larger file stays a link.
- A phone client is specified and is not part of the process that ships. The plugin loopback port is removed.

## Removed

Step 1 deleted these on purpose. The model suite does not assert them.

- The product is not archived: `ARCHIVED.md` and the README archive banner are gone (#152).
- No voice or audio: no dictation, no spoken replies, no voice command, no `kg-audio` crate, no `speech` feature, and a plugin manifest with an `audio` area is an unknown area (#153).
- No prediction: opening an unread file's diff shows the hunks at once and clears the mark (#154).
- No answer line: a permission question shows only its options; an answer stores the choice and the title, with no line (#154).
- No held news: when another thread finishes, the sidebar shows its new status at once, and the title bar has no waiting count (#154).
- No attention report: `kg usage attention` is not a command (#154).
- No unread-diffs preference. The book phrase is gone with that report (#154).
- No Usage page, no cost roll-up, and no token line (#155).
- `opened` and `file.predicted` are no longer written.
