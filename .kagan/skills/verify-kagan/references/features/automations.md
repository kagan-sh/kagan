## Sub-features

- Automations page: sentence rows, last-run diamonds, open/edit, pause/resume, run now, delete, open run thread.
- Add/update: name, prompt text, program line, ACP/terminal link, environment, options, schedule (every N minutes, daily, weekdays, cron, once).
- Scheduling lifecycle: next-run calculation, run start, queued/settled state, failure recording, last runs, deletion confirmation.
- Project context and New thread integration; automations opened from the project menu.

## How to get to it (user POV)

- Open the `kagan` footer menu → Automations, or a project's menu → Automations…; the automations page lists rows and a new automation's empty sentence.
- Fill name/text/program/schedule, Save; open a row to see its sentence, editable text, and run timeline; use Run now, Pause/Resume, Edit, and Delete.

## Driving it with kg ui / kg browser

- Seed or create an automation with `kg automation add --project-id <id> --program "sleep 100000" --every 60 <name> <body>` when checking rendering/run state, or drive the page form for the add/edit path.
- Wait for the page sentence/timeline elements in `kg ui snapshot --json`; click Pause/Resume/Run now and verify with `kg automation list --json` and `kg automation open`.
- Run now starts a thread and sends the text; read the thread log/status (`kg thread get`, `kg thread events`) and open the run's thread from the timeline.
- Verify persistence across a fresh isolated app on the same data dir when claiming saved schedules survive restart.

## Gotchas

- Automations do not run while kagan is quit; "Run now" is the deterministic path for a verification pass.
- Real schedules depend on local wall clock and the maintenance pass; do not sleep waiting for a 24-hour schedule in a verification run.
- Risky modes/options require the person's approval and synthetic input refuses them; deleting also uses a person confirmation path unless explicitly confirmed in-app.
- A run starts a program/thread with real side effects; use a harmless `sleep`/printing program and stop/quit the isolated app afterwards.
- The automations page is reached from the footer/project menu, not a Settings section; check the route in the snapshot.
