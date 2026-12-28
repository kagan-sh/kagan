use clap::Subcommand as _;
use kg_domain::{Appearance, Op, ThemeOp, ThreadId, ThreadOp};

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

#[test]
fn theme_cli_parses_modes_and_rejects_paths() {
    use clap::Parser;
    use kg_domain::Op::Theme;
    assert_eq!(
        super::cli::parse(&["theme", "set", "ocean", "light"]),
        Theme(ThemeOp::Set {
            theme: "ocean".into(),
            mode: Appearance::Light,
        })
    );
    assert!(crate::Cli::try_parse_from(["kg", "theme", "set", "../ocean", "light"]).is_err());
    assert!(crate::Cli::try_parse_from(["kg", "theme", "set", "ocean", "sepia"]).is_err());
    assert_eq!(
        super::cli::parse(&["theme", "set", "dev.kagan.example/midnight", "dark"]),
        Theme(ThemeOp::Set {
            theme: "dev.kagan.example/midnight".into(),
            mode: Appearance::Dark,
        })
    );
    assert_eq!(
        super::cli::parse(&[
            "theme",
            "new",
            "mine",
            "--from",
            "dev.kagan.example/midnight",
        ]),
        Theme(ThemeOp::New {
            id: "mine".into(),
            from: Some("dev.kagan.example/midnight".into()),
        })
    );
    assert!(crate::Cli::try_parse_from(["kg", "theme", "new", "dev.kagan.example/mine"]).is_err());
}

#[test]
fn edit_sent_and_continue_cli_parse() {
    let id = ThreadId("thr_1".into());
    assert_eq!(
        super::cli::parse(&["thread", "edit-sent", "thr_1", "3", "again"]),
        Op::Thread(ThreadOp::EditSent {
            id: id.clone(),
            seq: 3,
            text: "again".into(),
        })
    );
    assert_eq!(
        super::cli::parse(&[
            "thread", "continue", "thr_1", "--after", "5", "--title", "Onward"
        ]),
        Op::Thread(ThreadOp::Continue {
            id: id.clone(),
            after: Some(5),
            title: Some("Onward".into()),
        })
    );
    assert_eq!(
        super::cli::parse(&["thread", "continue", "thr_1"]),
        Op::Thread(ThreadOp::Continue {
            id,
            after: None,
            title: None,
        })
    );
}
