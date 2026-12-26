use super::files::toml;
use super::line::AGENTS;
use super::*;

#[test]
fn toml_takes_a_windows_path_as_a_literal_string() {
    assert_eq!(
        toml(r"C:\Program Files\kg.exe"),
        r"'C:\Program Files\kg.exe'"
    );
}

#[test]
fn toml_escapes_a_string_that_has_a_single_quote() {
    assert_eq!(toml(r#"it's "x" \ y"#), r#""it's \"x\" \\ y""#);
}

#[test]
fn note_with_appends_plugin_text() {
    let plain = note_with("thr_1", "", "");
    assert!(plain.contains("thr_1"));
    assert!(plain.contains("Task, Agent"));
    assert!(plain.contains("KG_THREAD_ID"));
    assert!(!plain.contains("persona"));
    assert!(!plain.contains("Instructions from your kagan instructions file:"));
    let with = note_with("thr_1", "", "Adopt this persona.");
    assert!(with.starts_with(&plain));
    assert!(with.ends_with("Adopt this persona."));
    let instructed = note_with("thr_1", "Call me Ada.", "");
    assert!(instructed.contains("\n\nCall me Ada."));
    assert!(instructed.contains("thr_1"));
}

#[test]
fn the_note_says_how_to_show_a_page_inline() {
    let plain = note_with("thr_1", "", "");
    assert!(plain.contains("```prototype"), "{plain}");
    assert!(plain.contains("kg-prototype"), "{plain}");
    assert!(plain.contains("runs no script"), "{plain}");
    assert!(plain.contains("kg browser"), "{plain}");
    assert!(plain.contains("kg diff"), "{plain}");
    assert!(plain.contains("kg preview"), "{plain}");
    assert!(plain.contains("kg automation"), "{plain}");
    assert!(plain.contains("kg thread ask"), "{plain}");
}

#[test]
fn the_note_offers_paste_only_to_a_terminal_child() {
    let plain = note_with("thr_1", "", "");
    assert!(
        plain.contains("a terminal child takes `kg thread paste --file`"),
        "{plain}"
    );
}

#[test]
fn the_note_puts_kagan_and_installed_plugins_first() {
    let plain = note_with("thr_1", "", "");
    assert!(plain.contains("Kagan first"), "{plain}");
    assert!(plain.contains("installed plugin tools"), "{plain}");
    assert!(plain.contains("matching installed plugin tool"), "{plain}");
    assert!(plain.contains("kg-plugin-commands"), "{plain}");
    assert!(plain.contains("/tmp/*.html"), "{plain}");
    assert!(plain.contains("ASCII art"), "{plain}");
    assert!(plain.contains("system browser"), "{plain}");
    assert!(plain.contains("kg skill"), "{plain}");
    assert!(plain.contains("kg theme"), "{plain}");
    assert!(plain.contains("kg preference"), "{plain}");
    assert!(plain.contains("kg keymap"), "{plain}");
    assert!(plain.contains("kg instructions"), "{plain}");
}

#[test]
fn the_note_does_not_forbid_git_diff_or_repeat_plugin_commands() {
    let plain = note_with("thr_1", "", "");
    assert!(!plain.contains("raw `git diff`"), "{plain}");
    assert_eq!(plain.matches("kg-plugin-commands").count(), 1, "{plain}");
}

fn line(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_owned()).collect()
}

#[test]
fn a_value_flag_hides_the_word_after_it_from_the_subcommand_check() {
    assert!(!subcommand(Known::Pi, &line(&["--model", "update"])));
    assert!(subcommand(Known::Pi, &line(&["--model=x", "update"])));
}

#[test]
fn a_flag_that_takes_no_value_leaves_the_next_word_a_subcommand() {
    assert!(subcommand(Known::Pi, &line(&["--verbose", "update"])));
    assert!(!subcommand(Known::Pi, &line(&["--verbose", "build"])));
}

#[test]
fn a_word_after_a_double_dash_is_the_subcommand_word() {
    assert!(subcommand(Known::Kimi, &line(&["--", "doctor"])));
    assert!(subcommand(Known::Kimi, &line(&["--", "login"])));
    assert!(!subcommand(Known::Kimi, &line(&["--", "fix the bug"])));
}

#[test]
fn every_agent_kind_has_a_name_in_the_picker_list() {
    for (_, kind) in AGENTS {
        let listed = AGENTS.iter().any(|(name, other)| {
            std::mem::discriminant(other) == std::mem::discriminant(kind)
                && kg_domain::KNOWN_PROGRAMS
                    .iter()
                    .any(|(command, _)| command == name)
        });
        assert!(listed, "an agent kind has no name in KNOWN_PROGRAMS");
    }
    assert!(known(Path::new("agent")).is_none());
}
