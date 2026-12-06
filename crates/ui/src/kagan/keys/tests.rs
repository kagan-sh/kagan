use super::chord_bindings;
use gpui_kit::TestAppContext;
use kg_domain::{Keymap, SHORTCUTS};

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
