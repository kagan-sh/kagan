Command map (add --help to any command for its arguments):

mcp: `kg mcp`.

connect: `kg connect`.

status: `kg status`.

guide: `kg guide`.

skill: `kg skill open`, `kg skill start`, `kg skill list`, `kg skill show`, `kg skill files`, `kg skill new`, `kg skill add`, `kg skill update`, `kg skill remove`.

open: `kg open`.

thread: `kg thread get`, `kg thread list`, `kg thread run`, `kg thread stop`, `kg thread cancel`, `kg thread option`, `kg thread input`, `kg thread resize`, `kg thread screen`, `kg thread scroll`, `kg thread select`, `kg thread copy`, `kg thread report`, `kg thread paste`, `kg thread send`, `kg thread queue`, `kg thread unqueue`, `kg thread edit-queued`, `kg thread steer`, `kg thread edit-sent`, `kg thread continue`, `kg thread terminal new`, `kg thread terminal list`, `kg thread terminal close`, `kg thread details`, `kg thread links`, `kg thread archive`, `kg thread unarchive`, `kg thread delete`, `kg thread delete-archived`, `kg thread delete-archived-many`, `kg thread set-pinned`, `kg thread notify`, `kg thread rename`, `kg thread move`, `kg thread parent`, `kg thread mark-read`, `kg thread metadata`, `kg thread set-metadata`, `kg thread events`, `kg thread wait-event`, `kg thread wait`, `kg thread ask`, `kg thread start-again`, `kg thread wake`, `kg thread tools`, `kg thread files`, `kg thread call-tool`, `kg thread interactions`, `kg thread search`.

automation: `kg automation add`, `kg automation update`, `kg automation run`, `kg automation pause`, `kg automation resume`, `kg automation delete`, `kg automation list`, `kg automation open`. The kg-automations skill has the time flags and examples.

project: `kg project list`, `kg project get`, `kg project add`, `kg project remove`, `kg project reorder`, `kg project set-program`.

program: `kg program list`, with `--project` for a project's default. Save a program line under a name with `kg program save`, giving the name and the line, such as "Claude, careful" and `claude --model claude-opus-5-5 --effort high`; saving a taken name changes its line. `kg program rename` gives one another name, `kg program remove` deletes it, and `kg program pin` pins it with `true` or unpins it with `false`. A saved program is listed by its name, pinned ones first, and starts its line.

env: `kg env list`, `kg env set`, `kg env remove`. A variable is set for every program kagan starts, or for one project with `--project`; a value comes from stdin, and `kg` never prints one.

environment: `kg environment get`, `kg environment restore`, `kg environment branches`, `kg environment setup`, `kg environment set-base`, `kg environment remove`.

plugin: `kg plugin cancel-install`, `kg plugin start`, `kg plugin command`, `kg plugin new`, `kg plugin check`, `kg plugin share`, `kg plugin reload`, `kg plugin dev`, `kg plugin preview start`, `kg plugin preview stop`, `kg plugin preview list`, `kg plugin logs`, `kg plugin types`, `kg plugin list`, `kg plugin remove`, `kg plugin install`, `kg plugin update`, `kg plugin outdated`, `kg plugin index add`, `kg plugin index list`, `kg plugin index remove`, `kg plugin search`, `kg plugin enable`, `kg plugin disable`, `kg plugin config get`, `kg plugin config set`, `kg plugin config clear`, `kg plugin use`, `kg plugin rail`.

sidebar: `kg sidebar`.

section: `kg section create`, `kg section rename`, `kg section delete`, `kg section file`.

saved-prompt: `kg saved-prompt add`, `kg saved-prompt edit`, `kg saved-prompt search`, `kg saved-prompt star`, `kg saved-prompt delete`, `kg saved-prompt send`.

theme: `kg theme get`, `kg theme set`, `kg theme new`, `kg theme folder`.

settings: `kg settings open`, `kg settings plugins`, `kg settings project`.

window: `kg window about`, `kg window hide`, `kg window hide-others`, `kg window show-all`, `kg window quit`, `kg window minimize`, `kg window zoom`, `kg window close`, `kg window next-thread`, `kg window previous-thread`, `kg window thread`, `kg window next-thread-needing-you`, `kg window toggle-review-wrap`, `kg window toggle-review-split`, `kg window toggle-activity-log`, `kg window command-list`, `kg window shortcut-sheet`, `kg window search-threads`, `kg window saved-prompts`, `kg window next-terminal`, `kg window previous-terminal`, `kg window open-local-link`, `kg window focus-next-section`, `kg window focus-previous-section`, `kg window previous-thread-needing-you`, `kg window focus-terminal`.

surface: `kg surface list`, `kg surface threads`, `kg surface open`, `kg surface close`, `kg surface snapshot`, `kg surface click`, `kg surface fill`, `kg surface type`, `kg surface press`, `kg surface select`, `kg surface scroll`.

keymap: `kg keymap get`, `kg keymap check`, `kg keymap set`, `kg keymap remove`, `kg keymap export`, `kg keymap import`, `kg keymap reset`.

preference: `kg preference get`, `kg preference set`.
notify: `kg notify test`.
instructions: `kg instructions get`, `kg instructions set`, `kg instructions clear`. The agent rules, global or `--project`; see `kg guide customize`.

ui: `kg ui snapshot`, `kg ui click`, `kg ui fill`, `kg ui type`, `kg ui press`, `kg ui select`, `kg ui key`, `kg ui attach`, `kg ui scroll`, `kg ui drag`, `kg ui drop`, `kg ui screenshot`, `kg ui resize`, `kg ui design`.

browser: `kg browser open`, `kg browser status`, `kg browser snapshot`, `kg browser goto`, `kg browser back`, `kg browser forward`, `kg browser reload`, `kg browser click`, `kg browser hover`, `kg browser fill`, `kg browser type`, `kg browser press`, `kg browser select`, `kg browser scroll`, `kg browser wait`, `kg browser console`, `kg browser eval`, `kg browser screenshot`, `kg browser close`, `kg browser tabs`, `kg browser tab-new`, `kg browser tab-select`, `kg browser tab-close`.

diff: `kg diff list`, `kg diff show`, `kg diff commits`, `kg diff open`, `kg diff annotate`, `kg diff annotations`, `kg diff clear`.

preview: `kg preview show` prints one file with the same rules as the Preview tab.

diagnostics: `kg diagnostics export`.

usage: `kg usage show` reads each signed-in provider's usage limits now, if the `usage-limits` preference is on (on when unset); `kg usage refresh` asks again. Nothing is saved.
update: `kg update check` reads the GitHub release list now; `kg update status` prints the version, the install kind and what the last check found. Only a person installs, from the window.
host: `kg host run`, `kg host install`, `kg host uninstall`, `kg host start`, `kg host stop`, `kg host status`, `kg host token`, `kg host pair`, `kg host devices`, `kg host revoke`.

Preferences and keys: `kg guide customize`.

Examples: `kg project list`, `kg thread get`, `kg thread run --program codex`, and `kg plugin list`.
