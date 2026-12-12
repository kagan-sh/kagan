# Automations

An automation runs a saved prompt on a schedule using a chosen program and folder. Automations run while kagan is open, never overlap (if a previous run is still active, the next trigger is skipped), and catch up once on launch if a scheduled run was missed while kagan was quit.

## Open Automations

Open **Automations** from **kagan → Automations**, press `Cmd+Alt+A` (`Ctrl+Shift+K, A` on Windows and Linux), choose **New automation…** from a thread's menu, or run:

```bash
kg automation open
```

## Create an automation

Click **New automation** to open the single-column form:

- **Name & Prompt**: give the automation a short name and the prompt body to send once the program starts.
- **Project, Folder & Program**: pick the project, whether to use a **New worktree** or the **Project folder**, and the program (Terminal or Chat). For Chat (ACP) automations in the CLI, pass `--link acp` (with optional `--option id=value`).
- **Schedule**:
  - **Daily** / **Weekdays**: enter the hour and minute in the typed time picker.
  - **Interval** / **One-time**: pick a preset span (or `--every` / `--in` in the CLI).
  - **Cron**: enter a 5-field local-time cron expression (e.g. `0 9 * * 1-5`).

kagan summarizes each automation in plain English, such as `Every weekday at 09:00 · Claude Code in webapp`. Standard cron expressions display as `Every day at HH:MM`, `Every weekday at HH:MM`, or `Cron <expr>`.

## Read runs, pause, and safety

Each automation row shows its schedule summary, a per-row **Enable / Pause** switch, a `…` menu, and diamond run indicators:

- **Filled diamond**: run succeeded.
- **Hatched diamond**: run failed.
- **Hollow diamond**: next scheduled run.

Open an automation to inspect its last-run status, timeline, and **All runs** (up to the last 10 runs). From the detail view or `…` menu you can:

- **Run now**: trigger an immediate run outside the schedule.
- **Pause / Resume**: stop or restart scheduled triggers without deleting the automation.
- **Delete**: requires your explicit approval (an agent cannot delete an automation).

If an automation fails **3 consecutive runs**, kagan automatically pauses it and posts a notice in the activity log so a broken prompt or missing program does not keep failing in the background.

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
