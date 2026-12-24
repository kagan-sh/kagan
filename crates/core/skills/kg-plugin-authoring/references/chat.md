# Draw or extend a chat

A chat thread draws its transcript in the window. A plugin may draw that body with a web panel, and it may add a button to the prompt row. It never draws the prompt box, Send, Cancel, the strip, the ended line or an approval, and it never answers one.

   ```json
   "powers": { "areas": ["chat"] },
   "ui": { "panels": [{ "id": "transcript", "title": "Chat", "web": "ui/chat.html",
                        "placement": "center", "replaces": "chat", "follows": "thread" }] },
   "commands": [{ "id": "improve", "title": "Improve", "when": "thread", "prompt": true }]
   ```

   `"follows": "thread"` gives the script `context().props.threadId`; without it the panel has no thread context. The person picks the plugin in Settings → Installed → Replace parts, or approves `kg plugin use chat <id>`.

   The page is HTML and JS served from `ui/chat.html`. It calls `window.kagan.request({ type: "items" })` and renders `{ rows, asked }` with ordinary DOM nodes; the script answers a `page` job with `items(threadId)` and `approvals(threadId)` from `kagan/chat`, using `context().threadId` or the message's `threadId`. On `onContextChanged`, the script can push fresh rows with `post("transcript", ...)` from `kagan/panel`; the page listens for the `kagan` event (`event.detail`).

   The prompt box and the reply, from a `"prompt": true` command's job, where `job.threadId` is the chat on screen:

   ```js
   const text = await draft(job.threadId);
   await setDraft(job.threadId, `Improve this:\n\n${text}`);
   await send(job.threadId, text); // the prompt; waits in the queue while a turn is open, refused when the agent is not running
   await cancel(job.threadId); // ends the reply, keeps the agent; refused when no turn is open
   ```

   Every event type and its fields are the log's own, the ones `threads.events` returns and the `kagan/chat` types in `kagan.d.ts` declare (`kg plugin types` writes them). Every call names a chat: a visible, unarchived `acp` thread. Any other thread is refused with `thread <id> is not a chat; its transcript is its terminal`.

   The open approvals and questions are `approvals(id)` — `{ interactionId, title, options: { id, label, role }[] }[]`, oldest first, never paged — where `role` is `"primary"`, `"safe"`, `"destructive"` or `null` and says how the host draws that option. The host draws and answers them, so a plugin keeps them by `interactionId` and never draws the buttons.

   A `"prompt": true` command is a button beside Send (at most four per manifest). `"header": true` draws a compact button in the shown thread's page header before `…` (at most three; overflow stays in the thread actions menu), while `"menu": true` adds a row in the thread actions menu. A command's `description` (one plain line of at most 200 characters) is the button's tooltip and falls back to the title, so a prompt button says what a click does to the draft before it is clicked. A new thread is `threads.spawn`, which needs `"areas": ["threads"]`.

   Safety: escape agent text with `textContent`, never `innerHTML`; link only http or https; keep no dialog or popup in a replacement; send heavy work to `process.run`. Read `references/manifest.md` for the rest of the manifest and `references/ui-controls.md` for page controls and theme.
