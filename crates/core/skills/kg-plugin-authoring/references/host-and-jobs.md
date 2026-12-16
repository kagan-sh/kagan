# Host calls and the job loop

   ```js
   // @ts-check
   import { View } from "gpui-kit";
   import { log, setStatus } from "kagan/host";
   import { next, reply, fail } from "kagan/jobs";

   export default class Plugin extends View {
     init(_props, cx) {
       cx.spawn(async () => {
         for (;;) {
           const job = await next();
           handle(job).then((value) => reply(job.id, value), (error) => fail(job.id, String(error)));
         }
       });
     }
     render() { return ""; }
   }

   async function handle(job) {
     if (job.kind === "command" && job.command === "hello") {
       log("info", "hello from the starter plugin");
       return null;
     }
     if (job.kind === "page" && job.message?.type === "hello") {
       return { echo: job.message.text ?? "" };
     }
     throw new Error(`Unknown job ${job.kind}`);
   }
   ```

   The entry draws no UI. The starter `ui/index.html` has HTML controls that call `window.kagan.post`/`request`; the script reads `page` jobs and replies (or pushes JSON with `post(panelId, value)` from `kagan/panel`).

   Job kinds the loop receives, and the reply each one expects:
   - `command` `{ command, threadId?, projectId? }`: reply `null`.
   - `tool` `{ name, input, threadId }`: reply `{ text, isError? }`.
   - `event` `{ type, threadId, projectId, data }`: reply nothing.
   - `cli` `{ command, argv, cwd, threadId?, projectId? }`: reply `{ exitCode, stdout, stderr }`.
   - `page` `{ panelId, message }`: reply value for `window.kagan.request`, ignored for `window.kagan.post`.
   - `instruct` `{ threadId, projectId }`: reply string or `{ text }`.
   - `schedule` `{ name }`: reply `null` when the run ends.
   - `call` `{ name, input, caller }`: any JSON value; a thrown error rejects the caller's `call`.

   Host calls come from `kagan/host` (`log`, `openPanel`, `openThread`, `toast`, `openUrl`, `addComment`, `setStatus`, `theme`, `context`, `onContextChanged`), `kagan/panel` (`post`, `load`), `kagan/threads`, `kagan/chat`, and the other `kagan/*` modules named by `powers.areas`. `threads.send(id, text)` needs the `threads` area. It types the text and presses Enter in any running program, at most 1 MiB, into whatever that program is reading now, and writes a user `message` only after the write succeeds. It does not queue on a terminal thread; on a chat thread it is the prompt, and while the agent replies it waits in that thread's queue until the reply ends. Empty text, control-only text, and a program that is not running are refused. `threads.spawn` starts a thread the way `kg thread run` does, with the same `link`, `options` and first-`prompt` rules, and `threads.startAgain(id)` runs a stopped thread's program again like `kg thread start-again`; both need the `threads` area. `process.dataDir` is this plugin's data folder (read-write through `fs/promises`); `process.env` is empty.

   Files under that folder need no extra power. A read outside it needs `powers.read` or a `folder` setting.

   `process.run(program, args)` finds `program` on the login-shell PATH (on Windows, the app's own PATH). It does not add the directory of the running binary. `powers.run` of `kg` fails with `program kg not found` unless that PATH already contains `kg`. On macOS the app binary is `/Applications/kagan.app/Contents/MacOS/kg`, and that directory is not on the login-shell PATH. When `kg` is found, `KG_DATA_DIR` and `KG_SOCKET` are passed only if this app was started with them, and the child then talks to this app.
