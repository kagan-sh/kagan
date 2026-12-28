use super::{Fixture, op};
use crate::tests::test_support::TestAppContext;
use crate::tests::test_support::kg_test;
use kg_domain::*;

#[kg_test]
async fn the_guide_contains_its_map(cx: &mut TestAppContext) {
    let _fixture = Fixture::new(cx).await;
    let OpResult::Text(guide) = op(Op::Guide { chapter: None }, cx).await.unwrap() else {
        panic!("guide")
    };
    assert!(guide.contains(include_str!("../guide-map.md")));
}

#[kg_test]
async fn the_customize_chapter_says_which_agents_get_instructions_and_how_to_reset_a_key(
    cx: &mut TestAppContext,
) {
    let _fixture = Fixture::new(cx).await;
    let OpResult::Text(text) = op(
        Op::Guide {
            chapter: Some(GuideChapter::Customize),
        },
        cx,
    )
    .await
    .unwrap() else {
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
