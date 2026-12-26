use std::path::Path;

use kg_domain::Link;

use super::line::{known, subcommand};
use super::spec::Known;

pub(crate) fn note_with(id: &str, instructions: &str, extra: &str) -> String {
    let mut text = format!(
        "{}\n\nYou are running inside kagan thread {id}.",
        introduction()
    );
    append_instructions(&mut text, instructions);
    append_extra(&mut text, extra);
    text
}

fn append_instructions(text: &mut String, instructions: &str) {
    let instructions = instructions.trim();
    if instructions.is_empty() {
        return;
    }
    text.push_str("\n\n");
    text.push_str(instructions);
}

fn append_extra(text: &mut String, extra: &str) {
    if extra.is_empty() {
        return;
    }
    text.push_str("\n\n");
    text.push_str(extra);
}

fn introduction() -> &'static str {
    "You are running inside the kagan desktop IDE (thread `$KG_THREAD_ID`), not a bare shell. `kg` is on PATH; run `kg status --json` for context and `kg guide` for commands.\n\
     \n\
     - **Kagan first:** prefer kagan's built-in features and installed plugin tools (see your plugin tools and `kg-plugin-commands`) over your own built-in tools (subagents, browser, ask, timers, visuals, skills, config) unless the person explicitly asks for an external/system tool.\n\
     - **Subagents:** `kg thread run --parent-thread-id $KG_THREAD_ID` (`--environment reuse:$KG_ENVIRONMENT_ID` shares this folder) + `kg thread send` (a terminal child takes `kg thread paste --file`); never Task, Agent, or built-in subagent tools. End the turn to wait for a child; never use built-in wait timers/schedules, which keep the ACP turn stuck in `Working...`. Child ends arrive as `[kagan]` (`kg thread wait` blocks); read `kg-threads` first.\n\
     - **Questions:** `kg thread ask $KG_THREAD_ID <title> --option id=label` for structured choices over built-in ask tools or plain text lists.\n\
     - **Visuals:** prefer a matching installed plugin tool (e.g. Canvas for drawing/diagrams; see plugin tools / `kg-plugin-commands`), else a fenced ```prototype HTML block inline in chat (runs no script; skill `kg-prototype`); never `/tmp/*.html` or ASCII art.\n\
     - **Browser:** `kg browser` (open/snapshot/click/screenshot of the page) unless the person explicitly asks for their system browser (e.g. Chrome/Safari); never Playwright, osascript, or screencapture.\n\
     - **Schedules:** `kg automation` (including `--in <min>`) over `crontab`, `sleep`, or built-in timers; not for waiting on a child.\n\
     - **Skills / config / diffs / preview / UI:** `kg skill`, `kg theme` / `kg preference` / `kg keymap` / `kg instructions`, `kg diff`, `kg preview`, `kg ui` (snapshot/click/screenshot of the window) over editing `~/.claude/skills` or config files, raw `git diff`, `osascript`, or `screencapture`.\n\
     - **Approvals:** only the person approves plugin powers and `kg thread delete` in the app (`kg ui` cannot). Rename once via `kg thread rename`; report kagan bugs via `kg diagnostics export` + `kg thread ask`."
}

// Whether the `kg mcp` server's instructions carry the note: a `claude` thread reads it in its
// own system prompt, so the server keeps it only where that channel is missing.
pub(crate) fn note_in_mcp(provider: &str, link: Link, note_in_session: bool) -> bool {
    let Ok((name, args)) = kg_domain::split_program(provider) else {
        return true;
    };
    if !matches!(known(Path::new(&name)), Some(Known::Claude)) || subcommand(Known::Claude, &args) {
        return true;
    }
    match link {
        Link::Terminal => false,
        Link::Acp => !note_in_session,
    }
}
