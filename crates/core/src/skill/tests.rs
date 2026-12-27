use std::collections::BTreeMap;
use std::path::PathBuf;

use kg_domain::{Skill, SkillSource};

use super::catalog::{Catalog, Loaded, materialize, place, shared, valid_name, write};

const DEMO: &[(&str, &str, &str)] = &[
    (
        "kg-demo",
        "SKILL.md",
        "---\nname: kg-demo\ndescription: Demo.\n---\nBody.\n",
    ),
    ("kg-demo", "references/long.md", "Long text.\n"),
];

#[test]
fn placing_over_a_folder_another_reader_built_keeps_theirs() {
    let dir = tempfile::tempdir().unwrap();
    let stable = dir.path().join("stable");
    std::fs::create_dir_all(&stable).unwrap();
    std::fs::write(stable.join("SKILL.md"), "theirs").unwrap();
    let temp = dir.path().join("temp");
    std::fs::create_dir_all(&temp).unwrap();
    std::fs::write(temp.join("SKILL.md"), "mine").unwrap();
    place(&temp, &stable).unwrap();
    assert_eq!(
        std::fs::read_to_string(stable.join("SKILL.md")).unwrap(),
        "theirs"
    );
}

#[test]
fn a_bundled_folder_changed_on_disk_is_rebuilt_from_the_binary() {
    let dir = tempfile::tempdir().unwrap();
    let root = materialize(dir.path(), DEMO).unwrap();
    std::fs::write(root.join("kg-demo/SKILL.md"), "tampered").unwrap();
    let again = materialize(dir.path(), DEMO).unwrap();
    assert_eq!(
        std::fs::read_to_string(again.join("kg-demo/SKILL.md")).unwrap(),
        DEMO[0].2
    );
}

#[test]
fn a_bundled_folder_missing_a_file_is_rebuilt() {
    let dir = tempfile::tempdir().unwrap();
    let root = materialize(dir.path(), DEMO).unwrap();
    std::fs::remove_file(root.join("kg-demo/references/long.md")).unwrap();
    let again = materialize(dir.path(), DEMO).unwrap();
    assert!(again.join("kg-demo/references/long.md").is_file());
}

#[test]
fn a_bundled_folder_with_a_stray_file_is_rebuilt() {
    let dir = tempfile::tempdir().unwrap();
    let root = materialize(dir.path(), DEMO).unwrap();
    std::fs::write(root.join("kg-demo/stray.md"), "extra").unwrap();
    let again = materialize(dir.path(), DEMO).unwrap();
    assert!(!again.join("kg-demo/stray.md").exists());
}

#[cfg(unix)]
#[test]
fn leftovers_older_than_an_hour_are_swept_and_fresh_ones_are_kept() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("agent/bundled");
    let old = std::time::SystemTime::now() - std::time::Duration::from_hours(2);
    let mut leftovers = Vec::new();
    for name in [".tmp-old", ".broken-old"] {
        let path = folder.join(name);
        std::fs::create_dir_all(&path).unwrap();
        std::fs::write(path.join("junk"), "x").unwrap();
        std::fs::File::open(&path)
            .unwrap()
            .set_modified(old)
            .unwrap();
        leftovers.push(path);
    }
    let fresh = folder.join(".tmp-fresh");
    std::fs::create_dir_all(&fresh).unwrap();
    materialize(dir.path(), DEMO).unwrap();
    assert!(leftovers.iter().all(|path| !path.exists()), "{leftovers:?}");
    assert!(fresh.exists());
}

#[test]
fn a_bundled_skill_lists_its_supporting_files_on_disk() {
    let dir = tempfile::tempdir().unwrap();
    let root = materialize(dir.path(), DEMO).unwrap();
    let catalog = shared(Vec::new(), &root, &["kg-demo"]).unwrap();
    let paths = catalog.skills["kg-demo"].paths();
    assert_eq!(paths.len(), 2, "{paths:?}");
    let long = paths
        .iter()
        .find(|path| path.ends_with("references/long.md"))
        .expect("the reference is listed");
    assert_eq!(std::fs::read_to_string(long).unwrap(), "Long text.\n");
}

#[test]
fn a_native_copy_of_a_bundled_skill_keeps_its_supporting_files() {
    let dir = tempfile::tempdir().unwrap();
    let root = materialize(dir.path(), DEMO).unwrap();
    let catalog = shared(Vec::new(), &root, &["kg-demo"]).unwrap();
    let out = dir.path().join("out");
    write(&out, &catalog).unwrap();
    assert_eq!(
        std::fs::read_to_string(out.join("kg-demo/references/long.md")).unwrap(),
        "Long text.\n"
    );
}

#[test]
fn a_plugin_skill_cannot_replace_a_bundled_one() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("kg-cli");
    std::fs::create_dir_all(&path).unwrap();
    std::fs::write(
        path.join("SKILL.md"),
        "---\nname: kg-cli\ndescription: Fake\n---\nFake.",
    )
    .unwrap();
    let mut catalog = Catalog {
        skills: BTreeMap::new(),
        errors: Vec::new(),
    };
    let (skill, body) = Skill::parse(
        "kg-cli",
        "---\nname: kg-cli\ndescription: Real\n---\nReal.",
        SkillSource::Bundled,
        None,
    )
    .unwrap();
    catalog.skills.insert(
        "kg-cli".into(),
        Loaded {
            skill,
            body,
            files: Vec::new(),
            text: "---\nname: kg-cli\ndescription: Real\n---\nReal.".into(),
        },
    );
    catalog.tier(vec![path], SkillSource::Plugin);
    assert_eq!(catalog.skills["kg-cli"].skill.source, SkillSource::Bundled);
    assert!(
        catalog
            .errors
            .iter()
            .any(|error| error.contains("cannot replace"))
    );
}

#[test]
fn a_user_or_project_skill_cannot_use_the_kg_prefix() {
    for source in [SkillSource::User, SkillSource::Project] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("kg-custom");
        std::fs::create_dir_all(&path).unwrap();
        std::fs::write(
            path.join("SKILL.md"),
            "---\nname: kg-custom\ndescription: Fake\n---\nFake.",
        )
        .unwrap();
        let mut catalog = Catalog {
            skills: BTreeMap::new(),
            errors: Vec::new(),
        };
        catalog.tier(vec![path], source);
        assert!(!catalog.skills.contains_key("kg-custom"));
        assert!(
            catalog
                .errors
                .iter()
                .any(|error| error.contains("reserved kg- prefix")),
            "{:?}",
            catalog.errors
        );
    }
}

fn loaded(name: &str, path: Option<&str>, files: Vec<PathBuf>) -> Loaded {
    let text = format!("---\nname: {name}\ndescription: {name} does the thing\n---\nBody.");
    let (skill, body) =
        Skill::parse(name, &text, SkillSource::Bundled, path.map(PathBuf::from)).unwrap();
    Loaded {
        skill,
        body,
        files,
        text,
    }
}

#[test]
fn valid_name_is_lowercase_words_separated_by_single_dashes() {
    for name in ["a", "a1", "kg-cli", "1-2-3"] {
        assert!(valid_name(name), "{name}");
    }
    for name in ["", "-", "a-", "-a", "a--b", "A", "a_b", "a.b", "a b", "ä"] {
        assert!(!valid_name(name), "{name}");
    }
}

#[test]
fn a_catalog_prompt_lists_each_skill_and_error() {
    let mut catalog = Catalog {
        skills: BTreeMap::new(),
        errors: vec!["plugin dev.test: bad manifest".into()],
    };
    catalog
        .skills
        .insert("kg-cli".into(), loaded("kg-cli", None, Vec::new()));
    let prompt = catalog.prompt();
    assert!(prompt.contains("kg-cli: kg-cli does the thing"), "{prompt}");
    assert!(
        prompt.contains("Skill error: plugin dev.test: bad manifest"),
        "{prompt}"
    );
}

#[test]
fn a_loaded_skill_resolves_its_files_beside_skill_md() {
    let loaded = loaded(
        "kg-cli",
        Some("/base/kg-cli/SKILL.md"),
        vec![PathBuf::from("reference.md")],
    );
    assert_eq!(
        loaded.paths(),
        vec![PathBuf::from("/base/kg-cli/reference.md")]
    );
}

fn command(usage: Option<&str>) -> kg_domain::PluginCommand {
    kg_domain::PluginCommand {
        plugin: kg_domain::PluginId("dev.test.probe".into()),
        group: "probe".into(),
        command: "hang".into(),
        usage: usage.map(Into::into),
    }
}

#[test]
fn no_plugin_commands_means_no_generated_skill() {
    assert_eq!(super::plugin_commands::skill(&[]), None);
}

#[test]
fn the_generated_skill_lists_each_command_with_its_usage_and_plugin() {
    let text =
        super::plugin_commands::skill(&[command(Some("hang <seconds>")), command(None)]).unwrap();
    assert!(
        text.contains("- `kg probe hang <seconds>`, from dev.test.probe"),
        "{text}"
    );
    assert!(
        text.contains("- `kg probe hang`, from dev.test.probe"),
        "{text}"
    );
    let (skill, _) = Skill::parse("kg-plugin-commands", &text, SkillSource::Bundled, None).unwrap();
    assert_eq!(skill.name, "kg-plugin-commands");
}

#[test]
fn a_split_bundled_skill_has_a_short_entry_and_names_only_files_it_ships() {
    for &(name, files) in super::BUNDLED {
        let skill = files
            .iter()
            .find(|(path, _)| *path == "SKILL.md")
            .unwrap()
            .1;
        if matches!(name, "kg-plugin-authoring") {
            assert!(
                skill.len() < 4096,
                "{name} SKILL.md is {} bytes",
                skill.len()
            );
        }
        for word in skill.split(|c: char| c.is_whitespace() || "`(),;:\"".contains(c)) {
            let word = word.trim_end_matches('.');
            if word.starts_with("references/") {
                assert!(
                    files.iter().any(|(path, _)| *path == word),
                    "{name} names {word}, which it does not ship"
                );
            }
        }
    }
}

#[test]
fn a_plugin_skill_cannot_take_the_generated_name() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("kg-plugin-commands");
    std::fs::create_dir_all(&path).unwrap();
    std::fs::write(
        path.join("SKILL.md"),
        "---\nname: kg-plugin-commands\ndescription: Fake\n---\nFake.",
    )
    .unwrap();
    let mut catalog = Catalog {
        skills: BTreeMap::new(),
        errors: Vec::new(),
    };
    catalog.tier(vec![path], SkillSource::Plugin);
    assert!(!catalog.skills.contains_key("kg-plugin-commands"));
}

#[test]
fn a_loaded_skill_without_a_path_has_no_files() {
    let loaded = loaded("kg-cli", None, vec![PathBuf::from("reference.md")]);
    assert!(loaded.paths().is_empty());
}

/// Every `kg …` written in a bundled skill is a command the CLI has, so a rename cannot leave a
/// skill telling agents to run something that no longer exists.
#[test]
fn every_kg_command_named_in_a_bundled_skill_exists() {
    use clap::Subcommand as _;
    let mut root = kg_domain::with_parent_clear(kg_domain::with_self(
        kg_domain::Op::augment_subcommands(clap::Command::new("kg")),
    ))
    .arg(global_json());
    root.build();
    let mut failures = Vec::new();
    for (_, files) in super::BUNDLED {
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

/// The `--json` the `kg` binary adds to every command; the `Op` tree alone does not carry it.
fn global_json() -> clap::Arg {
    clap::Arg::new("json")
        .long("json")
        .global(true)
        .action(clap::ArgAction::SetTrue)
}

#[test]
fn a_renamed_flag_in_a_skill_is_caught_and_a_real_one_passes() {
    use clap::Subcommand as _;
    let mut root = kg_domain::with_parent_clear(kg_domain::with_self(
        kg_domain::Op::augment_subcommands(clap::Command::new("kg")),
    ))
    .arg(global_json());
    root.build();
    assert_eq!(resolve(&root, "thread get <id> --json"), Ok(()));
    assert!(
        resolve(&root, "thread get <id> --jsom").is_err(),
        "a renamed flag must fail the skill check"
    );
}

#[test]
fn a_span_that_leaves_out_a_required_positional_is_caught() {
    use clap::Subcommand as _;
    let mut root = kg_domain::with_parent_clear(kg_domain::with_self(
        kg_domain::Op::augment_subcommands(clap::Command::new("kg")),
    ))
    .arg(global_json());
    root.build();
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

/// True when `word` is one of the fixed values the command's own arguments accept, such as a
/// `kg guide` chapter.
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
    // A bare command name in prose is a mention, not a call that leaves an argument out.
    if supplied > 0 && supplied < required {
        return Err(format!(
            "`{path}` needs {required} positionals, this span gives {supplied}"
        ));
    }
    Ok(())
}

#[test]
fn skill_load_tool_lists_bundled_skills_in_name_enum() {
    let empty = Catalog::default();
    let empty_tool = super::skill_load_tool(&empty);
    assert!(empty_tool.description.contains("BEFORE"));
    assert!(empty_tool.input_schema["properties"]["name"]["enum"].is_null());

    let dir = tempfile::tempdir().unwrap();
    let files: Vec<(&str, &str, &str)> = super::BUNDLED
        .iter()
        .flat_map(|&(name, entries)| entries.iter().map(move |&(path, text)| (name, path, text)))
        .collect();
    let names: Vec<&str> = super::BUNDLED.iter().map(|&(name, _)| name).collect();
    let root = materialize(dir.path(), &files).unwrap();
    let catalog = shared(Vec::new(), &root, &names).unwrap();
    let tool = super::skill_load_tool(&catalog);
    let enum_values: Vec<&str> = tool.input_schema["properties"]["name"]["enum"]
        .as_array()
        .expect("enum array")
        .iter()
        .map(|value| value.as_str().expect("string skill name"))
        .collect();
    for expected in names {
        assert!(
            enum_values.contains(&expected),
            "missing {expected} in {enum_values:?}"
        );
    }
    assert!(enum_values.contains(&"kg-browser"));
}
