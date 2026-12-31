## Sub-features

- Project folders, sidebar sections, thread rows, parent/child threads, and archived threads.
- New thread screen: project, program, folder/worktree environment, ACP link, options, prompt.
- Thread actions: open, archive/unarchive, delete, stop/cancel, start again, rename, pin, metadata.
- Pending questions and approvals; unread and needs-you attention; sidebar ordering and counts.
- Empty states and the setup guide.

## How to get to it (user POV)

- Start kagan on the empty window, add a project folder, and press New thread (`sidebar-new-thread` or Cmd/Ctrl+N).
- Pick a project, program, and environment, then Start; the thread row appears in the sidebar and opens in the center.
- Click a row to open it; right-click or use the thread menu (`thread-actions-trigger`) for Stop, Archive, Rename, and Delete.
- Use the sidebar's List options and Search threads (`secondary-shift-f`) to filter and reorder; the Archived row opens archived threads.

## Driving it with kg ui / kg browser

- Seed projects/threads with `kg project add` and `kg thread run --program "sleep 100000" --environment project-default` when the check is about display, not the start form.
- Click `sidebar-new-thread`, fill the start screen, and wait for `thread-<id>`; click the row and verify the center header and transcript/terminal.
- Use `kg thread get`, `kg thread list`, `kg thread archive`, `kg thread restore`, and `kg thread delete` to read back state; check the row moves to Archived and the archived count label updates.
- For a needs-you state, send a prompt to a chat stand-in or ask a question, then verify the row and attention header; answer via the UI only when it is not a person-only approval.

## Gotchas

- A new thread row can appear before the program finishes starting; wait for the status/attention settled state before claiming the run works.
- Archive and delete are distinct; deleting asks the person in the app, and synthetic `kg ui` cannot answer that approval.
- Worktree threads create a folder and branch; `project-default` avoids needing a git checkout in display-only checks.
- The sidebar can be hidden or narrow; click `right-sidebar-toggle`/`sidebar` toggles only after checking bounds in the snapshot.
- A thread left running keeps a child program; end it with `kg window quit` or the scene cleanup before finishing.
