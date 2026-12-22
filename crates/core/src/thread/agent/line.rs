use std::path::Path;

use super::spec::Known;

const CLAUDE_PERMISSION_FLAGS: &[&str] = &[
    "--dangerously-skip-permissions",
    "--allow-dangerously-skip-permissions",
];

pub(super) const AGENTS: &[(&str, Known)] = &[
    ("claude", Known::Claude),
    ("codex", Known::Codex),
    ("kimi", Known::Kimi),
    ("opencode", Known::OpenCode),
    ("pi", Known::Pi),
];

pub(super) fn known(program: &Path) -> Option<Known> {
    let stem = program.file_stem()?.to_str()?;
    AGENTS
        .iter()
        .find(|(name, _)| *name == stem)
        .map(|(_, kind)| *kind)
}

// Claude takes no flag before a subcommand, so kagan adds nothing to a line that names one. Codex
// takes its flags before a subcommand, so its overrides always apply. The other programs take flags
// before a subcommand, and a subcommand line is not a conversation.
pub(super) fn subcommand(known: Known, args: &[String]) -> bool {
    let spec = known.spec();
    if spec.subcommands.is_empty() {
        return false;
    }
    if matches!(known, Known::Claude) {
        return args
            .iter()
            .find(|arg| !CLAUDE_PERMISSION_FLAGS.iter().any(|flag| arg == flag))
            .is_some_and(|arg| spec.subcommands.contains(&arg.as_str()));
    }
    first_word(args, spec.value_flags).is_some_and(|arg| spec.subcommands.contains(&arg))
}

// The first argument that is not a flag, past the values of `value_flags`.
fn first_word<'a>(args: &'a [String], value_flags: &[&str]) -> Option<&'a str> {
    let mut args = args.iter();
    while let Some(text) = args.next() {
        if text == "--" {
            return args.next().map(String::as_str);
        }
        if text.starts_with('-') {
            if !text.contains('=') && value_flags.contains(&text.as_str()) {
                args.next();
            }
            continue;
        }
        return Some(text);
    }
    None
}
