use std::path::{Path, PathBuf};

use clap::CommandFactory as _;
use clap::Subcommand as _;

use crate::Cli;
use crate::cli::op::{Op as CliOp, with_parent_clear, with_self};

fn root_with_self() -> clap::Command {
    let mut root = with_parent_clear(with_self(CliOp::augment_subcommands(clap::Command::new(
        "kg",
    ))))
    .arg(global_json());
    root.build();
    root
}

fn global_json() -> clap::Arg {
    clap::Arg::new("json")
        .long("json")
        .global(true)
        .action(clap::ArgAction::SetTrue)
}

#[test]
fn every_kg_command_named_in_a_bundled_skill_exists() {
    let root = root_with_self();
    let mut failures = Vec::new();
    for (_, files) in kg_core::bundled_skills() {
        for (path, text) in *files {
            for span in code_spans(text) {
                if let Some(rest) = span.strip_prefix("kg ")
                    && let Err(unknown) = resolve(&root, rest)
                {
                    failures.push(format!("{path}: kg {rest} ({unknown})"));
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

fn live_root() -> clap::Command {
    let mut root = with_parent_clear(with_self(Cli::command()));
    root.build();
    root
}

fn fenced_kg_lines(text: &str) -> Vec<(usize, String)> {
    let mut lines = Vec::new();
    let mut open: Option<usize> = None;
    for (index, line) in text.lines().enumerate() {
        let trimmed = line.trim_start();
        let ticks = trimmed.bytes().take_while(|byte| *byte == b'`').count();
        if let Some(width) = open {
            if ticks >= width && trimmed[ticks..].trim().is_empty() {
                open = None;
                continue;
            }
            let command = trimmed.trim_end();
            if command.starts_with("kg ") {
                lines.push((index + 1, command.to_owned()));
            }
        } else if ticks >= 3 {
            open = Some(ticks);
        }
    }
    lines
}

fn skill_markdown_files() -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    let skills = root.join("crates/core/skills");
    let mut entries: Vec<_> = std::fs::read_dir(&skills)
        .expect("skills folder")
        .map(|entry| entry.expect("skill entry").path())
        .collect();
    entries.sort();
    for entry in entries {
        let file = entry.join("SKILL.md");
        if file.is_file() {
            files.push(file);
        }
    }
    let xtask = root.join("xtask/SKILL.md");
    assert!(xtask.is_file(), "missing {}", xtask.display());
    files.push(xtask);
    files
}

#[test]
fn every_fenced_kg_example_in_a_skill_matches_the_cli() {
    let root = live_root();
    let mut failures = Vec::new();
    let mut checked = 0;
    let files = skill_markdown_files();
    for path in &files {
        let text = std::fs::read_to_string(path).expect("read SKILL.md");
        for (line, command) in fenced_kg_lines(&text) {
            let rest = command
                .strip_prefix("kg ")
                .expect("fenced line starts with kg");
            checked += 1;
            if let Err(unknown) = resolve(&root, rest) {
                failures.push(format!("{}:{line}: {command} ({unknown})", path.display()));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    assert!(
        checked >= 50,
        "only {checked} fenced kg examples were checked"
    );
}

#[test]
fn a_renamed_flag_in_a_skill_is_caught_and_a_real_one_passes() {
    let root = root_with_self();
    assert_eq!(resolve(&root, "thread get <id> --json"), Ok(()));
    assert!(
        resolve(&root, "thread get <id> --jsom").is_err(),
        "a renamed flag must fail the skill check"
    );
}

#[test]
fn a_span_that_leaves_out_a_required_positional_is_caught() {
    let root = root_with_self();
    assert_eq!(
        resolve(&root, "thread ask <id> <title> --option <id=label>"),
        Ok(())
    );
    let error = resolve(&root, "thread ask <title> --option <id=label>").unwrap_err();
    assert!(
        error.contains("needs 2 positionals"),
        "the id before the title is required, so a span without it must fail: {error}"
    );
}

fn code_spans(text: &str) -> Vec<&str> {
    let mut spans = Vec::new();
    let mut fence = false;
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            fence = !fence;
            continue;
        }
        if fence {
            spans.push(line.trim());
        } else {
            for (index, part) in line.split('`').skip(1).enumerate() {
                if index % 2 == 0 {
                    spans.push(part);
                }
            }
        }
    }
    spans
}

fn is_a_value(command: &clap::Command, word: &str) -> bool {
    command.get_arguments().any(|arg| {
        arg.get_possible_values()
            .iter()
            .any(|value| value.get_name() == word)
    })
}

fn resolve(root: &clap::Command, rest: &str) -> Result<(), String> {
    let mut command = root;
    let mut at_root = true;
    let mut path = String::from("kg");
    let mut supplied = 0;
    let mut takes_value = false;
    for word in rest.split_whitespace() {
        if takes_value {
            takes_value = false;
            continue;
        }
        if let Some(flag) = word.strip_prefix("--") {
            let (name, attached) = match flag.split_once('=') {
                Some((name, _)) => (name, true),
                None => (flag, false),
            };
            let Some(arg) = command
                .get_arguments()
                .find(|arg| arg.get_long() == Some(name))
            else {
                return Err(format!("`{path} --{name}` is not one of its flags"));
            };
            takes_value = !attached && arg.get_action().takes_values();
            continue;
        }
        let plain = !word.starts_with('-')
            && word
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-');
        if plain && (!at_root || !matches!(word, "mcp" | "help")) {
            if let Some(next) = command.find_subcommand(word) {
                path.push(' ');
                path.push_str(word);
                command = next;
                at_root = false;
                continue;
            }
            if is_a_value(command, word) {
                return Ok(());
            }
            return Err(format!("`{path} {word}` is not a command"));
        }
        supplied += 1;
    }
    let required = command
        .get_arguments()
        .filter(|arg| arg.is_positional() && arg.is_required_set())
        .count();
    if supplied > 0 && supplied < required {
        return Err(format!(
            "`{path}` needs {required} positionals, this span gives {supplied}"
        ));
    }
    Ok(())
}

#[test]
fn every_kg_command_the_customize_chapter_names_exists() {
    let text = include_str!("../../../../docs/customize.md");
    let root = CliOp::augment_subcommands(clap::Command::new("kg"));
    let mut checked = 0;
    for span in text.split('`').skip(1).step_by(2) {
        let Some(rest) = span.strip_prefix("kg ") else {
            continue;
        };
        let words = rest
            .split_whitespace()
            .take_while(|word| word.bytes().all(|b| b.is_ascii_lowercase() || b == b'-'))
            .take(2);
        let mut command = &root;
        for word in words {
            if !command.has_subcommands() {
                break;
            }
            command = command
                .find_subcommand(word)
                .unwrap_or_else(|| panic!("`kg {word}` is not a command, in `{span}`"));
            checked += 1;
        }
    }
    assert!(checked >= 10, "only {checked} commands were checked");
}

#[test]
fn guide_names_every_preference() {
    let guide = include_str!("../../../../docs/customize.md");
    let behaviour = include_str!("../../../../docs/behaviour.md");
    let command = CliOp::augment_subcommands(clap::Command::new("kg"));
    let help = command
        .find_subcommand("preference")
        .expect("preference command")
        .get_about()
        .expect("preference help")
        .to_string();
    let (preferences, layout) = kg_core::preference_help_keys();
    for key in preferences {
        assert!(guide.contains(&format!("`{key}`")), "guide missing {key}");
        assert!(
            behaviour.contains(&format!("`{key}`")),
            "behaviour missing {key}"
        );
        assert!(help.contains(key), "help missing {key}");
    }
    for key in layout {
        assert!(
            guide.contains(&format!("`<window>.{key}`")),
            "guide missing {key}"
        );
        assert!(
            behaviour.contains(&format!("`<window>.{key}`")),
            "behaviour missing {key}"
        );
        assert!(
            help.contains(&format!("<window>.{key}")),
            "help missing {key}"
        );
    }
}
