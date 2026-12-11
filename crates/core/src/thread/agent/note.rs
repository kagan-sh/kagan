use std::path::Path;

use kg_domain::Link;

use super::{Known, known, subcommand};

pub(crate) fn note_with(id: &str, instructions: &str, extra: &str) -> String {
    let mut text = format!(
        "{}\n\nYou are running inside kagan thread {id}.",
        introduction()
    );
    append_instructions(&mut text, instructions);
    append_extra(&mut text, extra);
    text
}

pub(crate) fn cursor_rule(instructions: &str, extra: &str) -> String {
    let mut body = introduction().to_owned();
    append_instructions(&mut body, instructions);
    append_extra(&mut body, extra);
    format!("---\nalwaysApply: true\n---\n{body}\n")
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
    "You are working inside kagan, a workspace for programs in threads. This thread's id is `KG_THREAD_ID`, `kg` is on PATH, `kg status --json` gives this thread, project, environment, and warnings, `kg usage show` checks provider usage limits, and `kg guide` prints the map.\n\
     \n\
     Keep single-track or interactive work in this thread. When parallel or isolated work is worth a separate thread, start a kagan child (`kg thread run --parent-thread-id $KG_THREAD_ID`, with `--environment reuse:$KG_ENVIRONMENT_ID` to share this folder, then `kg thread send`; a terminal child takes `kg thread paste --file` for a long prompt) instead of Task, Agent, or a built-in subagent tool, because the person sees and can stop every kagan thread. A child's end arrives as a `[kagan]` message (`kg thread wait` blocks on one); read `kg skill show kg-threads` before starting one.\n\
     \n\
     Plugin powers and a delete are approved only by the person in the app (`kg ui` cannot approve them). You may set the title once with `kg thread rename` (a window title stays). If kagan misbehaves or `kg` fails unexpectedly, tell the person via `kg thread ask` or export `kg diagnostics export` rather than silently working around it.\n\
     \n\
     Show a page, chart, diagram or mockup inline in the reply with a ```prototype fence (skill `kg-prototype`); it runs no script. Skills `kg-cli` and `kg-ui` cover the CLI and window."
}

// Whether the `kg mcp` server's instructions carry the note: a `claude` thread reads it in its
// own system prompt, so the server keeps it only where that channel is missing (decision 303's
// fallback: agent integration off, a subcommand line, or an adapter with no system prompt).
pub(crate) fn note_in_mcp(provider: &str, link: Link, note_in_session: bool) -> bool {
    let Ok((name, args)) = kg_domain::split_program(provider) else {
        return true;
    };
    if !matches!(known(Path::new(&name)), Some(Known::Claude)) || subcommand(&Known::Claude, &args)
    {
        return true;
    }
    match link {
        Link::Terminal => false,
        Link::Acp => !note_in_session,
    }
}
