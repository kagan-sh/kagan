use std::collections::BTreeMap;
use std::path::PathBuf;

use kg_domain::SkillSource;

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
    let (skill, body) = super::parse_skill(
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
        super::parse_skill(name, &text, SkillSource::Bundled, path.map(PathBuf::from)).unwrap();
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
    let (skill, _) =
        super::parse_skill("kg-plugin-commands", &text, SkillSource::Bundled, None).unwrap();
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

const SKILL: &str = "\
---
name: demo
description: Does one thing
argument-hint: <path>
---

Body
";

#[test]
fn a_skill_reads_its_frontmatter_and_body() {
    let (skill, body) =
        super::parse_skill("demo", SKILL, SkillSource::User, None).expect("a skill");
    assert_eq!(skill.name, "demo");
    assert_eq!(skill.description, "Does one thing");
    assert_eq!(skill.hint.as_deref(), Some("<path>"));
    assert_eq!(body, "Body");
}

const VERIFY_KAGAN: &str = include_str!("../../../../.kagan/skills/verify-kagan/SKILL.md");

const VERIFY_KAGAN_FEATURES: &[(&str, &str)] = &[
    (
        "README.md",
        include_str!("../../../../.kagan/skills/verify-kagan/references/features/README.md"),
    ),
    (
        "threads.md",
        include_str!("../../../../.kagan/skills/verify-kagan/references/features/threads.md"),
    ),
    (
        "chat.md",
        include_str!("../../../../.kagan/skills/verify-kagan/references/features/chat.md"),
    ),
    (
        "terminal.md",
        include_str!("../../../../.kagan/skills/verify-kagan/references/features/terminal.md"),
    ),
    (
        "browser-tab.md",
        include_str!("../../../../.kagan/skills/verify-kagan/references/features/browser-tab.md"),
    ),
    (
        "diff-review.md",
        include_str!("../../../../.kagan/skills/verify-kagan/references/features/diff-review.md"),
    ),
    (
        "plugins-and-webviews.md",
        include_str!(
            "../../../../.kagan/skills/verify-kagan/references/features/plugins-and-webviews.md"
        ),
    ),
    (
        "command-palette.md",
        include_str!(
            "../../../../.kagan/skills/verify-kagan/references/features/command-palette.md"
        ),
    ),
    (
        "automations.md",
        include_str!("../../../../.kagan/skills/verify-kagan/references/features/automations.md"),
    ),
    (
        "settings-and-themes.md",
        include_str!(
            "../../../../.kagan/skills/verify-kagan/references/features/settings-and-themes.md"
        ),
    ),
    (
        "multi-surface-journeys.md",
        include_str!(
            "../../../../.kagan/skills/verify-kagan/references/features/multi-surface-journeys.md"
        ),
    ),
];

#[test]
fn the_verify_kagan_project_skill_parses_with_its_manual_invocation_flag() {
    let (skill, body) = super::parse_skill("verify-kagan", VERIFY_KAGAN, SkillSource::User, None)
        .expect("verify-kagan parses");
    assert_eq!(skill.name, "verify-kagan");
    assert!(!skill.description.trim().is_empty());
    assert!(VERIFY_KAGAN.contains("\ndisable-model-invocation: true\n"));
    assert!(body.contains("Doctor preflight"), "body: {body}");
}

#[test]
fn verify_kagan_feature_references_keep_the_four_heading_shape() {
    let headings = [
        "## Sub-features",
        "## How to get to it (user POV)",
        "## Driving it with kg ui / kg browser",
        "## Gotchas",
    ];
    for &(name, text) in VERIFY_KAGAN_FEATURES {
        if name == "README.md" {
            assert!(text.contains("threads.md"), "{name} lists features");
            continue;
        }
        let found: Vec<&str> = text
            .lines()
            .filter(|line| line.starts_with("## "))
            .collect();
        assert_eq!(found, headings, "{name}");
    }
}

#[test]
fn a_skill_refuses_a_mismatched_name_or_missing_frontmatter() {
    assert!(super::parse_skill("other", SKILL, SkillSource::User, None).is_err());
    assert!(super::parse_skill("demo", "Body", SkillSource::User, None).is_err());
    let bad_hint = SKILL.replace("<path>", "\"two\\nlines\"");
    assert!(super::parse_skill("demo", &bad_hint, SkillSource::User, None).is_err());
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

#[test]
fn disable_model_invocation_defaults_false_and_parses_true() {
    let (skill, _) = super::parse_skill("demo", SKILL, SkillSource::User, None).expect("a skill");
    assert!(!skill.disable_model_invocation);
    let hidden = SKILL.replace(
        "argument-hint: <path>\n",
        "argument-hint: <path>\ndisable-model-invocation: true\n",
    );
    let (skill, _) = super::parse_skill("demo", &hidden, SkillSource::User, None)
        .expect("a skill that opts out");
    assert!(skill.disable_model_invocation);
}

#[test]
fn a_catalog_prompt_omits_disabled_skills_but_keeps_them_lookupable() {
    let mut catalog = Catalog {
        skills: BTreeMap::new(),
        errors: Vec::new(),
    };
    let mut hidden = loaded("kg-hidden", None, Vec::new());
    hidden.skill.disable_model_invocation = true;
    catalog.skills.insert("kg-hidden".into(), hidden);
    catalog
        .skills
        .insert("kg-cli".into(), loaded("kg-cli", None, Vec::new()));
    let prompt = catalog.prompt();
    assert!(prompt.contains("kg-cli: kg-cli does the thing"), "{prompt}");
    assert!(!prompt.contains("kg-hidden"), "{prompt}");
    let shown = catalog
        .get("kg-hidden")
        .expect("explicit lookup still works");
    assert!(shown.skill.disable_model_invocation);
}
