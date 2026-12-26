# Host calls, entry and standard modules

The entry is an ES module; a default export is ignored. Top-level code runs on load, and load ends when the module body first suspends on a top-level `await` or completes. Run the job loop at top level:

```js
// @ts-check
import { log } from "kagan/host";
import { fail, next, reply } from "kagan/jobs";

for (;;) {
  const job = await next();
  handle(job).then(
    (value) => reply(job.id, value === undefined ? null : value),
    (error) => fail(job.id, error && error.message ? error.message : String(error)),
  );
}

async function handle(job) {
  if (job.kind === "command" && job.command === "hello") {
    log("info", "hello from the starter plugin");
    return null;
  }
  if (job.kind === "page") {
    return { echo: job.message };
  }
  throw new Error(`Unknown job ${job.kind}: ${job.name ?? ""}`);
}
```

Jobs may be handled at once and replied to in any order (`reply(id, value)`, `fail(id, message)` are sync). Budgets count engine-thread CPU time, not wall time: 5 s for the synchronous part of load, 50 ms per synchronous slice of a job, event, timer or page call, each with a 30 s wall-clock backstop for blocking host calls (a blocking host call is not interrupted: it runs to completion, then JS keeps running until the next interrupt check stops the script); more than 1.5 s of engine-thread CPU time in any sliding 5 s wall-clock window stops the script and clears its timers; 64 MiB memory and 1 MiB stack per plugin. A loop past a budget fails that call, unloads the script (its continuations do not run, and its processes, sidecar, watches and downloads close), and the plugin row says why until the person reloads, re-enables or updates it; heavy work goes to `process.run`. A failed plugin does not load again on restart until the person reloads, re-enables or updates it.

Values crossing the host boundary may nest at most 16 levels deep and hold at most 10,000 items in one array; a script may have at most 1,024 host calls pending. Timers are clamped in the host: timeouts wait at least 4 ms and intervals at least 10 ms, a plugin may have at most 10,000 timers pending, and adding one past that throws a `RangeError`.

Job kinds the loop receives, and the reply each expects:

- `command` `{ command, threadId?, projectId? }`: reply `null`.
- `tool` `{ name, input, threadId }`: reply `{ text, isError? }`.
- `event` `{ type, threadId, projectId, data }`: reply nothing.
- `cli` `{ command, argv, cwd, threadId?, projectId? }`: reply `{ exitCode, stdout, stderr }`.
- `page` `{ panelId, message }`: reply value for `window.kagan.request`, ignored for `window.kagan.post`.
- `instruct` `{ threadId, projectId }`: reply string or `{ text }`.
- `schedule` `{ name }`: reply `null` when the run ends.
- `call` `{ name, input, caller }`: any JSON value; a thrown error rejects the caller's `call`.

## Standard modules and globals

The entry and its relative modules may import these built-ins; a relative import is confined to the plugin folder (no `..`, no absolute path, no symlinks, 8 MiB per module).

- `path`: `join`, `resolve`, `normalize`, `isAbsolute`, `dirname`, `basename`, `extname`, `relative`, `parse`, `format`, `sep`, `delimiter` (also a default object).
- `os`: `platform()`, `arch()`, `homedir()`, `tmpdir()`, `EOL` (also a default object).
- `process`: `env` (empty object: kagan provides no host variables and no power grants one), `platform`, `arch`, `dataDir` (this plugin's data folder, the base of relative `fs/promises` paths; also a default object).
- `crypto`: `randomBytes(size)` → `Uint8Array` (at most 16 MiB; `.toString("hex")` gives hex), `randomUUID()`, `getRandomValues(typedArray)` (at most 64 KiB), `createHash("sha256").update(data, "utf8"?).digest("hex" | "base64")` (also a default object and the global `crypto`).
- `console`: `debug`, `log`, `info`, `warn`, `error`, written to the plugin log (the `console` module default-exports the global).
- Globals: `setTimeout`/`clearTimeout`, `setInterval`/`clearInterval`, `queueMicrotask`, `TextEncoder`/`TextDecoder` (UTF-8 only), `URL`/`URLSearchParams`, `crypto`, `process`, `fetch`, `localStorage`.

Refused imports: `node:*`, `buffer`, `zlib`, `net`, `url`, `websocket` (module not found), and every `gpui-*` specifier (fails load with `Made for kagan's old plugin UI. Update it to a version for kagan 0.27.0 or later.`). There is no `Buffer` and no WebSocket.

### `fetch`

`fetch(url, { method?, headers?, body? })` uses only the manifest's `powers.fetch` grants: a remote hostname is HTTPS on port 443; a local entry is `http://127.0.0.1:<port>` with its explicit port (a manifest `http://localhost:<port>` grant is stored as `127.0.0.1`, and requests must use `127.0.0.1`), at most eight local entries. IP literals (except a granted `127.0.0.1`), userinfo, ungranted hosts or methods, and proxy use are refused. Redirects are followed and re-authorized at every hop (at most 10); an HTTPS downgrade, a cross-origin redirect for a non-GET request, and a cross-origin redirect carrying `Authorization` or caller-supplied headers are refused. Request body and reply cap at 8 MiB (UTF-8 string or `Uint8Array`), the timeout is 30 s, and the default `User-Agent` is kagan's unless the script sets one. Prohibited headers are `host`, `content-length`, `connection`, `expect`, `proxy-authenticate`, `proxy-authorization`, `te`, `trailer`, `transfer-encoding` and `upgrade`. It returns a response with `status`, `ok`, `url`, `headers.get(name)`/`headers.has(name)`, `text()`, `json()`, `arrayBuffer()` and `bytes()`. Calls run off the engine thread, at most four plugin network calls run at once (the rest wait), and calls cancel on unload. An HTTP failure carries `error.kind` one of `cancelled`, `redirect-refused`, `timeout`, `too-big`, `invalid`, `curl`, `curl-missing`, `io`, `malformed` or `sink`; validation and authorization failures carry no kind.

### `fs/promises`

`readFile(path, encoding?)`, `writeFile(path, contents)`, `mkdir(path, { recursive? })`, `readdir(path, { withFileTypes? })`, `stat(path)`, `unlink(path)`, `rename(from, to)` and `exists(path)` are async and run off the engine thread. A relative path resolves inside the plugin's data folder. Reads are confined to the read roots (the plugin folder, the data folder, approved `folder` settings and `powers.read` folders; a symlink that leaves a root is refused); writes (`writeFile`, `mkdir`, `unlink`, `rename`) are allowed only inside the data folder and refuse symlinks on the path. `writeFile` writes a temp sibling and renames it, reads cap at 64 MiB, writes at 8 MiB, `readdir` caps at 10,000 entries, and `readFile` returns a string with encoding `"utf8"`/`"utf-8"` (or `{ encoding: "utf8" }`); without an encoding it returns a `Uint8Array`, and any other encoding is refused. `stat` returns `{ isFile(), isDirectory(), isSymbolicLink(), size, mtimeMs }`; `readdir` returns sorted names, or `{ name, isFile(), isDirectory(), isSymbolicLink() }` with `withFileTypes: true`.

### `localStorage`

Synchronous `getItem(key)` → string or `null`, `setItem(key, value)`, `removeItem(key)`, `clear()`. Values are strings and persist in one JSON file in the plugin data folder, capped at 1 MiB (one value and the whole file). It needs no power. Writes use a temp file and rename.

### `kagan/files` watches

`watch(path)` arms a watch on one file inside the read roots (16 paths per plugin), `unwatch(path)` stops it, and `changed()` waits for the sorted paths that changed since the last call. A watch says only that the file changed, including an editor's temp-file rename; read the file again after `changed()`.

```js
await watch(join(process.dataDir, "timeline.json"));
for (;;) {
  await changed();
  // read again, then post the update
}
```

Never poll a file or a page; watch the file and `post`. One `changed()` may wait at a time, and unload drops the watches.

## Host calls

Host calls come from `kagan/host` (`pluginId`, `log`, `settings`, `call`, `context`, `onContextChanged`, `theme`, `setStatus`, `setCommandState`, `setCommandTitle`, `threadOnScreen`, `openThread`, `openNewThread`, `openPanel`, `openUrl`, `toast`, `addComment`, `pasteIntoThread`, `writeClipboardPng`), `kagan/panel` (`post`, `load`), `kagan/threads`, `kagan/chat`, and the other `kagan/*` modules named by `powers.areas`; `fs/promises`, `kagan/files`, `kagan/jobs`, `kagan/panel` and `kagan/host` are always granted. An unlisted area fails with an error that names it. `settings()` returns the declared settings, with a secret's text or `null`; never put a secret in a page, log or reply. `writeClipboardPng(pngBase64)` is sync and needs `powers.clipboard.write` (Linux refuses it).

`setCommandState(commandId, { on, threadId? })` sync sets whether one of this plugin's commands with `"kind": "toggle"` is on. Without `threadId` it sets the global state; with `threadId` it sets that thread's state. A thread's own state wins over the global state, and both default off. The host draws the switch in the prompt row and header and reports `"on"` or `"off"` as its `kg ui` value. `setCommandTitle(commandId, text, { threadId? })` sync sets a declared command's label globally or per thread with the same precedence; the secret redaction runs first, then the title must be one plain line of 1 to 40 characters with no control or bidi characters. Both return nothing and need no power or area beyond the plugin's own commands; state is kept in memory only and clears on unload, disable, remove, reload and crash. The host also exposes `setStatus(text, { tone, tooltip? })`: `tone` defaults to `quiet`, and `tooltip` is an optional plain line checked and redacted like `text`.

`openThread(threadId)`, `openNewThread({ projectId? })`, `openPanel(panelId, props?)` (props reach the panel through `onContextChanged`), and `openUrl(url)` are host calls. `openNewThread` opens the New thread screen scoped to `projectId`; without it, it chooses the project the way New thread does (the chosen sidebar project, the shown thread's project, or the first project). It rejects a project that does not exist, and when no project exists it rejects with `Add a project first.`. `openThread`, `openNewThread` and `toast` resolve once the window has them.

`threads.send(id, text)` needs the `threads` area. It types the text and presses Enter in any running program, at most 1 MiB, into whatever that program is reading now, and writes a user `message` only after the write succeeds. It does not queue on a terminal thread; on a chat thread it is the prompt, and while the agent replies it waits in that thread's queue until the reply ends. Empty text, control-only text, and a program that is not running are refused. `threads.spawn` starts a thread the way `kg thread run` does, with the same `link`, `options` and first-`prompt` rules, and `threads.startAgain(id)` runs a stopped thread's program again like `kg thread start-again`; both need the `threads` area. `process.dataDir` is this plugin's data folder (read-write through `fs/promises`); `process.env` is empty.

A user `message` written by a plugin send (`threads.send`, `threads.spawn`'s first `prompt`, or `chat.send`) is stamped by the host with `origin: { kind: "plugin", pluginId, userGesture: false }`; extra plugin arguments cannot add or change it, and the person's own sends have no `origin`.

Files under the data folder and the plugin folder need no extra power. A read outside them needs `powers.read` or a `folder` setting.

`process.run(program, args, options?)` finds `program` on the login-shell PATH (on Windows, the app's own PATH). It does not add the directory of the running binary. A manifest `powers.run` grant of `kg` is refused when the manifest is read. Exec-capable programs (`git`, `tar`, `sh`, `env`, `node`, `python`, other shells and launchers) can run any command as the person, and the install card says `; it can run any command as you`; the `threads` area can do the same by typing into a thread. `KG_*` and `KAGAN_*`, `KG_DATA_DIR` and `KG_SOCKET` included, are never passed to a child program, even with `"env": "inherit"`.

### `kagan/sidecar`

Granted when `powers.sidecar` is not empty. `start(program, args, { port, env? })` runs one granted data-folder program on a declared loopback port (a busy port on `127.0.0.1` or `[::1]` rejects with `error.kind === "port-busy"`) and resolves once it has spawned; `running` means spawned, not answering. `args` are visible to every local user in the process list, so keep secrets in a file or an `allowEnv` variable, never in `args`. `stop()` kills the tree; `status()` reads the current status or `null`. A crash restarts after 1 s, then 5 s; three crashes in 10 minutes leave it `failed` and the plugin row says why. `restarting` and `failed` carry a typed `reason` (`crashed`, `port-busy` or `invalid`; `invalid` also on `stopped` after a failed first spawn, else `null`) so a plugin never matches error text; `tail` is the program's output only. `changed(afterSeq)` waits for the status past `afterSeq`, so no change is missed:

```js
import * as sidecar from "kagan/sidecar";

for (let seq = 0; ;) {
  const { seq: next, state, reason, port, tail } = await sidecar.changed(seq);
  seq = next;
  if (state === "restarting" && reason === "port-busy") { await sidecar.stop(); break; }
  if (state === "failed") throw new Error(tail);
  if (state === "running") await ready(port);
}
```

Unloading, disabling, reloading or quitting kills the sidecar with its plugin; call `start` again after a reload.
