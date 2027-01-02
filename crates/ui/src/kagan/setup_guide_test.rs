use kg_domain::ThreadId;

use super::{Setting, guide_notice, guide_visible, hides_itself};

#[test]
fn the_guide_waits_for_the_saved_choice_to_load() {
    assert!(!guide_visible(false, Some(true)));
    assert!(!guide_visible(false, None));
    assert!(guide_visible(true, Some(true)));
    assert!(!guide_visible(true, None));
    assert!(!guide_visible(true, Some(false)));
}

#[test]
fn the_guide_hides_itself_only_when_all_five_steps_are_done() {
    let all = [true; 5];
    assert!(hides_itself(Some(true), false, all));
    assert!(!hides_itself(
        Some(true),
        false,
        [true, true, true, false, true]
    ));
    assert!(!hides_itself(
        Some(true),
        false,
        [true, true, true, true, false]
    ));
}

#[test]
fn a_replay_keeps_the_guide_open_even_when_it_is_all_done() {
    assert!(!hides_itself(Some(true), true, [true; 5]));
}

#[test]
fn a_hidden_or_unsettled_guide_is_not_hidden_again() {
    assert!(!hides_itself(Some(false), false, [true; 5]));
    assert!(!hides_itself(None, false, [true; 5]));
}

#[test]
fn asking_for_the_guide_with_a_thread_open_says_where_it_is() {
    let thread = ThreadId("thr_open".into());
    assert!(
        guide_notice(Setting::Show, Some(&thread))
            .is_some_and(|said| said.contains("empty window"))
    );
    assert!(guide_notice(Setting::Show, None).is_none());
    assert!(
        guide_notice(Setting::Hide, Some(&thread)).is_some_and(|said| said.contains("Settings"))
    );
}
