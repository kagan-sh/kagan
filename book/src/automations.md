# Automations

An automation runs a saved prompt on a schedule in a chosen program and folder. Automations run while kagan is open, never overlap (a trigger is skipped while the previous run is active), and catch up once on launch after a missed run.

## Open Automations

Open **Automations** from **kagan → Automations**, press `Cmd+Alt+A` (`Ctrl+Shift+K, A` on Windows and Linux), choose **New automation…** from a thread's menu, or run `kg automation open`.

## Create an automation

**New automation** opens a single-column form:

- **Name & Prompt**: short name and prompt text sent once the program starts.
- **Project, Folder & Program**: project, **New worktree** or **Project folder**, and program (Terminal or Chat). Chat (ACP) automations in the CLI take `--link acp` and optional `--option id=value`.
- **Schedule**:
  - **Daily** / **Weekdays**: hour and minute in the typed time picker.
  - **Interval** / **One-time**: preset span (or CLI `--every` / `--in`).
  - **Cron**: 5-field local-time expression (e.g. `0 9 * * 1-5`).

kagan summarizes each automation in plain English, such as `Every weekday at 09:00 · Claude Code in webapp`. Standard cron expressions show as `Every day at HH:MM`, `Every weekday at HH:MM`, or `Cron <expr>`.

## Read runs, pause, and safety

Each row shows its schedule summary, **Enable / Pause** switch, `…` menu, and run diamonds:

- **Filled**: succeeded. **Hatched**: failed. **Hollow**: next scheduled run.

Open an automation to inspect last-run status, timeline, and **All runs** (last 10 runs). From the detail view or `…` menu:

- **Run now**: trigger outside the schedule.
- **Pause / Resume**: stop or restart triggers without deleting the automation.
- **Delete**: requires your approval; an agent cannot delete an automation.

After **3 consecutive failed runs**, kagan pauses the automation and posts an activity log notice.

## Manage from the terminal

```bash
kg automation list
kg automation add --project-id <project-id> --program claude --weekdays 09:00 "Morning triage" "Check open PRs and failing tests."
kg automation add --project-id <project-id> --program claude --link acp --option model=sonnet --every 60 "Hourly check" "Summarize new errors."
kg automation run <id>
kg automation pause <id>
kg automation resume <id>
kg automation delete <id>
```
