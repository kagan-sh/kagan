#![expect(
    clippy::disallowed_types,
    reason = "temporary W0-B allowlist: std::process::Command call sites are cleaned up in W1 and W2"
)]
use clap::{FromArgMatches, Parser};

use kg_domain::{ConfigOp, Op, OpError, OpResult, PluginOp, ProgramOp, ThreadId, ThreadOp};
use serde_json::Value;

use crate::{Cli, Command, json_error};

use super::socket::{drop_inherited_ids, set_env};

#[path = "../../tests/common/mod.rs"]
mod common;

use common::assert_json_error;

pub(super) fn parse(args: &[&str]) -> Op {
    drop_inherited_ids();
    match Cli::try_parse_from(std::iter::once("kg").chain(args.iter().copied()))
        .unwrap()
        .command
    {
        Some(Command::Op(op)) => kg_domain::Op::from(*op),
        _ => panic!("{args:?} is not an op"),
    }
}

#[test]
fn an_ask_parses_other_and_option_descriptions() {
    let op = parse(&[
        "thread",
        "ask",
        "t",
        "Which way?",
        "--option",
        "a=Left",
        "--describe",
        "a=Go left",
        "--other",
    ]);
    let Op::Thread(ThreadOp::Ask {
        other,
        describe,
        options,
        ..
    }) = op
    else {
        panic!("an ask parses");
    };
    assert!(other, "the flag reaches the op");
    assert_eq!(describe, vec![("a".to_owned(), "Go left".to_owned())]);
    assert_eq!(options[0].description, None);
}

#[test]
fn kg_update_checks_and_reads_status_but_cannot_install() {
    assert_eq!(
        parse(&["update", "check"]),
        Op::Update(kg_domain::UpdateOp::Check)
    );
    assert_eq!(
        parse(&["update", "status"]),
        Op::Update(kg_domain::UpdateOp::Status)
    );
    assert!(Cli::try_parse_from(["kg", "update", "install"]).is_err());
}

#[test]
fn cli_program_keeps_a_line_with_its_flags_as_one_name_and_one_line() {
    let line = "claude --model claude-opus-5-5 --effort high";
    assert_eq!(
        parse(&["program", "save", "Claude, careful", line]),
        Op::Program(ProgramOp::Save {
            name: "Claude, careful".into(),
            line: line.into(),
            acp: false,
            icon: None,
        })
    );
    assert_eq!(
        parse(&["program", "pin", "Claude, careful", "true"]),
        Op::Program(ProgramOp::Pin {
            name: "Claude, careful".into(),
            pinned: true,
        })
    );
    assert!(Cli::try_parse_from(["kg", "program", "pin", "Claude, careful"]).is_err());
}

#[test]
fn cli_config_set_takes_negative_numbers_without_a_separator() {
    for text in ["-0", "-2.5", "-1e2"] {
        let Op::Plugin(PluginOp::Config {
            op: ConfigOp::Set { value, .. },
            ..
        }) = parse(&["plugin", "config", "p", "set", "retries", text])
        else {
            panic!("{text} is not a config set");
        };
        assert_eq!(value, Some(serde_json::from_str(text).unwrap()), "{text}");
    }
}

#[test]
fn top_level_command_variants_stay_the_five_named_ones() {
    fn kind(args: &[&str]) -> &'static str {
        match Cli::try_parse_from(std::iter::once("kg").chain(args.iter().copied()))
            .expect("a top-level command parses")
            .command
            .expect("a subcommand is present")
        {
            Command::Mcp { .. } => "mcp",
            Command::Host { .. } => "host",
            Command::Connect { .. } => "connect",
            Command::Op(_) => "op",
            Command::Plugin(_) => "plugin",
        }
    }
    assert_eq!(kind(&["mcp", "--thread", "t"]), "mcp");
    assert_eq!(kind(&["host", "status"]), "host");
    assert_eq!(kind(&["connect", "127.0.0.1:1"]), "connect");
    assert_eq!(kind(&["probe"]), "plugin");
    assert_eq!(kind(&["status"]), "op");
}

#[test]
fn cli_without_command_opens() {
    let cli = Cli::try_parse_from(["kg"]).unwrap();
    assert!(cli.command.is_none());
    assert!(matches!(
        Cli::try_parse_from(["kg", "mcp", "--thread", "thr_1"])
            .unwrap()
            .command,
        Some(Command::Mcp { .. })
    ));
}
#[test]
fn a_missing_id_names_the_variable_that_would_fill_it() {
    match std::env::var("KG_TEST_ID_HINT").ok().as_deref() {
        Some("set") => {
            let cli = Cli::try_parse_from(["kg", "--json", "thread", "get"]).unwrap();
            let Some(Command::Op(op)) = cli.command else {
                panic!("get");
            };
            assert!(cli.json);
            assert_eq!(
                kg_domain::Op::from(*op),
                Op::Thread(ThreadOp::Get {
                    id: ThreadId("thr_1".into()),
                })
            );
        }
        Some("missing") => {
            for (args, variable) in [
                (&["thread", "get"][..], "KG_THREAD_ID"),
                (&["project", "get"][..], "KG_PROJECT_ID"),
                (&["environment", "get"][..], "KG_ENVIRONMENT_ID"),
            ] {
                let argv: Vec<String> = std::iter::once("kg")
                    .chain(args.iter().copied())
                    .map(String::from)
                    .collect();
                let Err(error) = Cli::try_parse_from(argv.clone()) else {
                    panic!("{args:?} parsed without an id");
                };
                let value: Value = serde_json::from_str(&json_error(&error, &argv)).unwrap();
                assert_json_error(
                    &value,
                    "invalid",
                    &format!("set {variable}, or pass the id"),
                );
            }
            let argv = ["kg", "thread", "run"].map(String::from);
            let Err(error) = Cli::try_parse_from(argv.clone()) else {
                panic!("thread run parsed without its arguments");
            };
            let value: Value = serde_json::from_str(&json_error(&error, &argv)).unwrap();
            assert!(value["error"].get("hint").is_none(), "{value}");
            // `--self` names the thread, so the missing argument here is the project.
            let _thread = set_env("KG_THREAD_ID", std::ffi::OsStr::new("thr_self"));
            let argv = ["kg", "thread", "move", "--self"].map(String::from);
            let Err(error) = crate::command().try_get_matches_from(argv.clone()) else {
                panic!("thread move parsed without its project");
            };
            let value: Value = serde_json::from_str(&json_error(&error, &argv)).unwrap();
            assert_eq!(
                value["error"]["hint"],
                "set KG_PROJECT_ID, or pass --project-id"
            );
        }
        _ => {
            let run = |mode: &str, thread: Option<&str>| {
                let mut command = std::process::Command::new(std::env::current_exe().unwrap());
                command
                    .env("KG_TEST_ID_HINT", mode)
                    .env_remove("KG_PROJECT_ID")
                    .env_remove("KG_ENVIRONMENT_ID")
                    .args([
                        "--exact",
                        "tests::cli::a_missing_id_names_the_variable_that_would_fill_it",
                    ]);
                if let Some(id) = thread {
                    command.env("KG_THREAD_ID", id);
                } else {
                    command.env_remove("KG_THREAD_ID");
                }
                let output = command.output().unwrap();
                assert!(
                    output.status.success(),
                    "{}\n{}",
                    String::from_utf8_lossy(&output.stdout),
                    String::from_utf8_lossy(&output.stderr)
                );
            };
            run("set", Some("thr_1"));
            run("missing", None);
        }
    }
}

#[test]
fn a_command_that_ends_a_thread_refuses_the_id_from_the_environment() {
    let _thread = set_env("KG_THREAD_ID", std::ffi::OsStr::new("thr_self"));
    for verb in crate::cli::op::OWN_THREAD {
        let mut words = vec!["thread", verb];
        if verb == "move" {
            words.extend(["--project-id", "p"]);
        }
        let Err(OpError::Invalid(message)) = check_target(&words) else {
            panic!("{verb} accepted the environment's id");
        };
        assert_eq!(
            message,
            format!("kg thread {verb} needs a thread id; {}", crate::SELF_HINT),
            "{verb}"
        );
    }
}

#[test]
fn an_empty_thread_id_is_refused_by_each_command_that_changes_one() {
    let _thread = set_env("KG_THREAD_ID", std::ffi::OsStr::new(""));
    for verb in crate::cli::op::OWN_THREAD {
        let mut words = vec!["thread", verb];
        if verb == "move" {
            words.extend(["--project-id", "p"]);
        }
        assert!(
            matches!(
                check_target(&words),
                Err(OpError::Invalid(message)) if message == format!("kg thread {verb} needs a thread id; {}", crate::SELF_HINT)
            ),
            "{verb} accepted an empty environment id"
        );
    }
}

#[test]
fn a_command_that_changes_a_thread_takes_the_id_it_is_given() {
    let _thread = set_env("KG_THREAD_ID", std::ffi::OsStr::new("thr_self"));
    assert_eq!(check_target(&["thread", "archive", "thr_1"]), Ok(()));
    assert_eq!(check_target(&["thread", "get"]), Ok(()));
    assert_eq!(
        parse(&["thread", "get"]),
        Op::Thread(ThreadOp::Get {
            id: ThreadId("thr_self".into())
        })
    );
}

#[test]
fn self_names_the_thread_that_runs_the_command() {
    let _thread = set_env("KG_THREAD_ID", std::ffi::OsStr::new("thr_self"));
    for verb in crate::cli::op::OWN_THREAD {
        let mut words = vec!["thread", verb, "--self"];
        if verb == "move" {
            words.extend(["--project-id", "p"]);
        }
        assert_eq!(check_target(&words), Ok(()), "{verb}");
    }
    let argv = ["kg", "thread", "archive", "--self"].map(String::from);
    let matches = crate::command().try_get_matches_from(argv).unwrap();
    let cli = Cli::from_arg_matches(&matches).unwrap();
    let Some(Command::Op(op)) = cli.command else {
        panic!("archive is an op");
    };
    assert_eq!(
        kg_domain::Op::from(*op),
        Op::Thread(ThreadOp::Archive {
            id: ThreadId("thr_self".into())
        })
    );
}

#[test]
fn archiving_the_callers_own_named_thread_needs_the_self_flag() {
    let _thread = set_env("KG_THREAD_ID", std::ffi::OsStr::new("thr_self"));
    let Err(error) = check_target(&["thread", "archive", "thr_self"]) else {
        panic!("archive accepted the caller's own thread id without --self");
    };
    assert!(
        matches!(&error, OpError::Invalid(message) if message.contains("--self")),
        "{error}"
    );
    assert_eq!(check_target(&["thread", "archive", "--self"]), Ok(()));
    assert_eq!(check_target(&["thread", "archive", "thr_other"]), Ok(()));
}

#[test]
fn an_id_and_self_together_are_refused() {
    let _thread = set_env("KG_THREAD_ID", std::ffi::OsStr::new("thr_self"));
    let Err(OpError::Invalid(message)) = check_target(&["thread", "archive", "thr_1", "--self"])
    else {
        panic!("archive accepted an id and --self");
    };
    assert_eq!(
        message,
        "kg thread archive takes a thread id or --self, not both"
    );
}

#[test]
fn a_thread_command_that_ends_one_names_the_way_to_name_a_thread() {
    drop_inherited_ids();
    for (args, hint) in [
        (&["thread", "stop"][..], crate::SELF_HINT),
        (&["thread", "stop", "--self"][..], crate::NO_CALLER),
    ] {
        let argv: Vec<String> = std::iter::once("kg")
            .chain(args.iter().copied())
            .map(String::from)
            .collect();
        let Err(error) = crate::command().try_get_matches_from(argv.clone()) else {
            panic!("{args:?} parsed without an id");
        };
        let value: Value = serde_json::from_str(&json_error(&error, &argv)).unwrap();
        assert_eq!(value["error"]["kind"], "invalid");
        assert_eq!(value["error"]["hint"], hint, "{args:?}");
    }
}

fn check_target(words: &[&str]) -> Result<(), OpError> {
    let argv: Vec<String> = std::iter::once("kg")
        .chain(words.iter().copied())
        .map(String::from)
        .collect();
    let matches = crate::command()
        .try_get_matches_from(argv)
        .unwrap_or_else(|error| panic!("{words:?}: {error}"));
    crate::thread_target(&matches)
}

#[test]
fn thread_tool_takes_its_id_and_name_positionally() {
    if std::env::var_os("KG_TEST_DEFAULTS").is_some() {
        let cli = Cli::try_parse_from(["kg", "thread", "call-tool", "thr_1", "echo"]).unwrap();
        let Some(Command::Op(op)) = cli.command else {
            panic!("call-tool is not an op");
        };
        let op = kg_domain::Op::from(*op);
        let Op::Thread(ThreadOp::CallTool { id, name, .. }) = op else {
            panic!("call-tool is not a thread tool");
        };
        assert_eq!(id, ThreadId("thr_1".into()));
        assert_eq!(name, "echo");
        return;
    }
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .env("KG_TEST_DEFAULTS", "1")
        .args([
            "--exact",
            "tests::cli::thread_tool_takes_its_id_and_name_positionally",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn unknown_subcommands_go_to_plugins() {
    let cli = Cli::try_parse_from(["kg", "probe", "say", "a", "b"]).unwrap();
    let Some(Command::Plugin(words)) = cli.command else {
        panic!("plugin command")
    };
    assert_eq!(words, ["probe", "say", "a", "b"]);
    let cli = Cli::try_parse_from(["kg", "probe", "--help"]).unwrap();
    let Some(Command::Plugin(words)) = cli.command else {
        panic!("plugin help")
    };
    assert_eq!(words, ["probe", "--help"]);
}

#[test]
fn a_mistyped_built_in_gets_a_hint_and_a_plugin_command_does_not() {
    use std::ffi::OsString;
    let words = |words: &[&str]| words.iter().map(OsString::from).collect::<Vec<_>>();
    assert_eq!(
        crate::suggestion(&words(&["projcts", "list"])).as_deref(),
        Some("project")
    );
    assert_eq!(crate::suggestion(&words(&["zzz", "say"])), None);
}

#[test]
fn a_guessed_verb_names_the_command_that_exists() {
    for (argv, expected) in [
        (
            &["kg", "thread", "show", "thr_1"][..],
            Some("did you mean `kg thread get`?"),
        ),
        (
            &["kg", "environment", "list"][..],
            Some("did you mean `kg environment get`?"),
        ),
        (
            &["kg", "diff", "get", "thr_1"][..],
            Some("did you mean `kg diff show`?"),
        ),
        (&["kg", "thread", "zzz"][..], None),
    ] {
        let Err(error) = Cli::try_parse_from(argv) else {
            panic!("{argv:?} parsed");
        };
        let words = argv.iter().map(ToString::to_string).collect::<Vec<_>>();
        assert_eq!(crate::hint(&error, &words).as_deref(), expected, "{argv:?}");
    }
}

#[test]
fn cli_browser_console_formats_entries_as_lines() {
    let entries = [
        kg_domain::BrowserConsoleEntry {
            level: "log".into(),
            message: "hello".into(),
        },
        kg_domain::BrowserConsoleEntry {
            level: "error".into(),
            message: "boom".into(),
        },
    ];
    assert_eq!(
        crate::cli::format::browser_console(&entries),
        "[log] hello\n[error] boom\n"
    );
    assert_eq!(crate::cli::format::browser_console(&[]), "");
}

#[test]
fn cli_diff_annotations_prints_no_json_when_empty() {
    assert_eq!(
        crate::cli::format::diff_result(&OpResult::DiffAnnotations(Vec::new())),
        Some(String::new())
    );
}

#[test]
fn cli_browser_text_omits_an_empty_title_and_text() {
    let snapshot = kg_domain::BrowserSnapshot {
        url: "https://example.com/login".into(),
        title: String::new(),
        controls: vec![kg_domain::BrowserControl {
            ref_id: 2,
            role: "textbox".into(),
            name: "Email".into(),
            context: None,
            value: Some("ada@example.com".into()),
            focused: false,
            disabled: false,
            checked: None,
        }],
        text: String::new(),
        truncated: false,
    };
    assert_eq!(
        crate::cli::format::browser_snapshot(&snapshot),
        "https://example.com/login\n[2] textbox \"Email\" value=\"ada@example.com\"\n"
    );
}

#[test]
fn env_set_given_a_value_argument_says_the_value_comes_on_stdin() {
    let argv: Vec<String> = ["kg", "env", "set", "NAME", "value"]
        .map(String::from)
        .into();
    let error = Cli::try_parse_from(&argv)
        .err()
        .expect("a value argument is unexpected");
    let hint = crate::hint(&error, &argv).expect("a hint for the value");
    assert!(hint.contains("stdin"), "{hint}");
}

#[test]
fn text_ends_with_one_newline_in_a_terminal_and_is_unchanged_in_a_pipe() {
    let mut out = Vec::new();
    crate::cli::write_text(&mut out, "rules", true).unwrap();
    assert_eq!(out, b"rules\n");
    out.clear();
    crate::cli::write_text(&mut out, "rules\n", true).unwrap();
    assert_eq!(out, b"rules\n");
    out.clear();
    crate::cli::write_text(&mut out, "rules", false).unwrap();
    assert_eq!(out, b"rules");
}

#[cfg(unix)]
#[test]
fn a_word_that_is_not_utf8_becomes_lossy_text_instead_of_a_panic() {
    use std::os::unix::ffi::OsStringExt as _;
    let words = crate::argv_words([
        std::ffi::OsString::from("kg"),
        std::ffi::OsString::from_vec(vec![0xff, b'a']),
    ]);
    assert_eq!(words, ["kg", "\u{fffd}a"]);
}

#[test]
fn setting_a_chord_needs_a_key_unless_reset() {
    assert!(Cli::try_parse_from(["kg", "keymap", "set", "NewThread"]).is_err());
    assert!(Cli::try_parse_from(["kg", "keymap", "set", "NewThread", "--reset"]).is_ok());
}

#[test]
fn parent_takes_a_parent_id_or_clear_but_not_both() {
    let matches = |words: &[&str]| {
        let argv: Vec<String> = words.iter().copied().map(String::from).collect();
        crate::command()
            .try_get_matches_from(argv)
            .unwrap_or_else(|error| {
                panic!("{words:?}: {error}");
            })
    };
    for words in [
        ["kg", "thread", "parent", "thr_1", "thr_2", "--clear"].as_slice(),
        ["kg", "thread", "parent", "thr_1"].as_slice(),
    ] {
        let matches = matches(words);
        let Err(OpError::Invalid(message)) = crate::parent_target(&matches) else {
            panic!("{words:?} names a parent and --clear, or neither");
        };
        assert!(
            message.starts_with("kg thread parent"),
            "{words:?}: {message}"
        );
    }
    for words in [
        ["kg", "thread", "parent", "thr_1", "thr_2"].as_slice(),
        ["kg", "thread", "parent", "thr_1", "--clear"].as_slice(),
    ] {
        let matches = matches(words);
        assert_eq!(crate::parent_target(&matches), Ok(()), "{words:?}");
    }
}
fn plugin_cli_call(words: &[&str]) -> (String, String, Vec<String>) {
    let arguments = words.iter().map(std::ffi::OsString::from).collect();
    let Ok(Op::Plugin(PluginOp::Cli {
        name,
        command,
        argv,
        ..
    })) = crate::plugin_cli(arguments)
    else {
        panic!("{words:?} is not a plugin cli call");
    };
    (name, command, argv)
}

#[test]
fn plugin_cli_routes_help_bare_and_subcommand_help_unchanged() {
    assert_eq!(
        plugin_cli_call(&["probe", "--help"]),
        ("probe".into(), "--help".into(), vec![])
    );
    assert_eq!(
        plugin_cli_call(&["probe", "-h"]),
        ("probe".into(), "-h".into(), vec![])
    );
    assert_eq!(
        plugin_cli_call(&["probe"]),
        ("probe".into(), String::new(), vec![])
    );
    assert_eq!(
        plugin_cli_call(&["probe", "say", "--help"]),
        ("probe".into(), "say".into(), vec!["--help".into()])
    );
    assert_eq!(
        plugin_cli_call(&["nosuch", "--help"]),
        ("nosuch".into(), "--help".into(), vec![])
    );
}
