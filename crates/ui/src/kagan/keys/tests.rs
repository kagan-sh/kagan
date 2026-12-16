use super::chord_bindings;
use gpui_kit::TestAppContext;
use kg_domain::{KeyPlatform, Keymap, SHORTCUTS};

const SNAPSHOT: &str = include_str!("../../../tests/fixtures/keys.txt");

#[gpui_kit::test]
fn registered_actions_and_default_keymap_match_snapshot(cx: &mut TestAppContext) {
    cx.update(|cx| {
        let mut names = cx.all_action_names().to_vec();
        names.sort_unstable();
        let mut bound = chord_bindings(&Keymap::default(), cx)
            .into_iter()
            .map(|binding| binding.action().name().to_owned())
            .collect::<Vec<_>>();
        bound.sort();
        bound.dedup();
        let mut keymap = SHORTCUTS
            .iter()
            .map(|shortcut| {
                let chord = |platform| {
                    kg_domain::default_chord(shortcut.name, platform).unwrap_or_default()
                };
                format!(
                    "{} {} mac={} windows={} linux={}",
                    shortcut.name,
                    shortcut.action,
                    chord(KeyPlatform::Mac),
                    chord(KeyPlatform::Windows),
                    chord(KeyPlatform::Linux),
                )
            })
            .collect::<Vec<_>>();
        keymap.sort();
        let actual = format!(
            "actions\n{}\nbound\n{}\nkeymap\n{}\n",
            names.join("\n"),
            bound.join("\n"),
            keymap.join("\n"),
        );
        assert_eq!(actual, SNAPSHOT);
    });
}

#[gpui_kit::test]
fn a_shortcut_saved_as_a_sequence_binds_both_keys(cx: &mut TestAppContext) {
    cx.update(|cx| {
        let mut keymap = Keymap::default();
        keymap.set(
            "OpenSkills".into(),
            kg_domain::KeyContext::Window,
            "ctrl-shift-k k".into(),
        );
        let bindings = chord_bindings(&keymap, cx);
        let skills = bindings
            .iter()
            .find(|binding| binding.action().name().ends_with("OpenSkills"))
            .expect("OpenSkills is bound");
        assert_eq!(skills.keystrokes().len(), 2);
    });
}

#[gpui_kit::test]
fn every_shortcut_builds_an_action(cx: &mut TestAppContext) {
    cx.update(|cx| {
        // SendReview binds in the review's own context and in its input, so one more binding.
        let bound = SHORTCUTS
            .iter()
            .filter(|shortcut| {
                !kg_domain::default_chord(shortcut.name, kg_domain::KeyPlatform::host())
                    .unwrap_or_default()
                    .is_empty()
            })
            .count()
            + 1;
        assert_eq!(chord_bindings(&Keymap::default(), cx).len(), bound);
        for shortcut in SHORTCUTS {
            assert!(
                cx.build_action(shortcut.action, None).is_ok(),
                "{}",
                shortcut.action
            );
        }
    });
}
