use kg_domain::*;

#[test]
fn the_guide_contains_its_map() {
    let OpResult::Text(guide) = crate::dispatch::guide::read(None) else {
        panic!("guide")
    };
    assert!(guide.contains(include_str!("../guide-map.md")));
}

#[test]
fn the_customize_chapter_says_which_agents_get_instructions_and_how_to_reset_a_key() {
    let OpResult::Text(text) = crate::dispatch::guide::read(Some(GuideChapter::Customize)) else {
        panic!("guide")
    };
    assert!(text.contains("`claude`, `codex` and `pi`"), "{text}");
    assert!(
        text.contains("`kimi` and `opencode` do not get them"),
        "{text}"
    );
    assert!(
        text.contains(r#"kg keymap set <action> "" --reset"#),
        "{text}"
    );
    assert!(text.contains("off by default"));
    assert!(text.contains("16 KiB"), "{text}");
    assert!(text.contains("kg instructions set"), "{text}");
    assert!(text.contains(".kagan/instructions.md"), "{text}");
}
