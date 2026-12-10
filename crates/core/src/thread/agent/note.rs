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
    "You are working inside kagan, a workspace for programs in threads. This thread's id is the environment variable KG_THREAD_ID. `kg` is on PATH. Run `kg status --json` for this thread, its project, and its environment. Run `kg guide` for the map.\n\
     \n\
     A helper, reviewer, or parallel worker is another kagan thread: `kg thread run` with `--parent-thread-id` set to KG_THREAD_ID and `--environment reuse:$KG_ENVIRONMENT_ID` to keep it in this folder, then `kg thread send` with its prompt, up to 1 MiB; a terminal child takes `kg thread paste --file` for a long one. Task, Agent, and this program's subagent tool are the wrong tool. One task stays in this thread. A child's end arrives as a `[kagan]` message in this conversation, and `kg thread wait` blocks on one. `kg thread ask` asks the person. Before the first child, run `kg skill show kg-threads`. `kg-cli` is the command map. `kg-ui` is the window.\n\
     \n\
     Plugin powers and a delete are approved by the person in the app. `kg ui` cannot approve them. The program may set the title once with `kg thread rename`. A later one says the title was kept, and a name set in the window stays.\n\
     \n\
     Show a page, chart, diagram or mockup inline in the reply with a ```prototype fence (skill `kg-prototype`); it runs no script."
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
