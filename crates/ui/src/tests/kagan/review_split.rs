use gpui_kit::{AppContext as _, TestAppContext, px, size};
use kg_domain::DiffSide;

use crate::kagan::review_read;

use super::review::two_changes;
use super::{
    bounds_of, chord, click, open, repo_thread, row_top, selected_of, show_panels, shows, value_of,
    wait_until,
};

fn tops_differ(cx: &mut TestAppContext, window: gpui_kit::AnyWindowHandle) -> bool {
    (row_top(cx, window, "comment-Old-2") - row_top(cx, window, "comment-New-2")).abs() > 0.5
}

#[gpui_kit::test]
fn side_by_side_pairs_a_replacement_and_remembers_the_choice(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let (thread, repo) = repo_thread(cx, window, data.path());
    two_changes(cx, window, &repo);
    cx.simulate_window_resize(window, size(px(2000.), px(900.)));
    cx.run_until_parked();
    click(cx, window, "change-notes.txt");
    wait_until(cx, |cx| shows(cx, window, "comment-Old-2"));
    assert_eq!(selected_of(cx, window, "review-split"), Some(false));
    assert!(tops_differ(cx, window));

    click(cx, window, "review-split");
    wait_until(cx, |cx| {
        selected_of(cx, window, "review-split") == Some(true)
    });
    wait_until(cx, |cx| !tops_differ(cx, window));
    assert_eq!(
        cx.update(|cx| review_read::review_horizontal_limit(kagan.read(cx))),
        Some(0.)
    );
    let old_x = bounds_of(cx, window, "comment-Old-2").origin.x;
    let new_x = bounds_of(cx, window, "comment-New-2").origin.x;
    assert!(old_x < new_x, "old {old_x} beside new {new_x}");

    cx.simulate_keystrokes(window, &chord("ToggleSplit"));
    wait_until(cx, |cx| {
        selected_of(cx, window, "review-split") == Some(false)
    });
    wait_until(cx, |cx| tops_differ(cx, window));

    click(cx, window, "review-split");
    wait_until(cx, |cx| {
        selected_of(cx, window, "review-split") == Some(true)
    });
    cx.update_window(window, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    let task = cx.update(crate::kagan::open);
    let _reopened = cx.foreground_executor().block_test(task).unwrap();
    cx.run_until_parked();
    let window = cx.update(|cx| cx.windows()[0]);
    click(cx, window, &format!("thread-{}", thread.0));
    show_panels(cx, window);
    wait_until(cx, |cx| shows(cx, window, "change-notes.txt"));
    click(cx, window, "change-notes.txt");
    wait_until(cx, |cx| {
        selected_of(cx, window, "review-split") == Some(true)
    });
}

#[gpui_kit::test]
fn a_comment_on_either_side_lands_on_that_side(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let (_thread, repo) = repo_thread(cx, window, data.path());
    two_changes(cx, window, &repo);
    cx.simulate_window_resize(window, size(px(2000.), px(900.)));
    cx.run_until_parked();
    click(cx, window, "change-notes.txt");
    wait_until(cx, |cx| shows(cx, window, "comment-Old-2"));
    click(cx, window, "review-split");
    wait_until(cx, |cx| !tops_differ(cx, window));

    click(cx, window, "comment-Old-2");
    wait_until(cx, |cx| shows(cx, window, "review-comment-input"));
    cx.simulate_input(window, "on the old line");
    cx.run_until_parked();
    click(cx, window, "review-add-comment");
    assert_eq!(
        cx.update(|cx| review_read::review_note_sides(kagan.read(cx))),
        vec![(DiffSide::Old, 2)]
    );

    click(cx, window, "comment-New-2");
    wait_until(cx, |cx| shows(cx, window, "review-comment-input"));
    cx.simulate_input(window, "on the new line");
    cx.run_until_parked();
    click(cx, window, "review-add-comment");
    assert_eq!(
        cx.update(|cx| review_read::review_note_sides(kagan.read(cx))),
        vec![(DiffSide::Old, 2), (DiffSide::New, 2)]
    );

    wait_until(cx, |cx| shows(cx, window, "review-remove-0"));
    wait_until(cx, |cx| shows(cx, window, "review-remove-1"));
    let old = bounds_of(cx, window, "review-remove-0");
    let new = bounds_of(cx, window, "review-remove-1");
    let right = bounds_of(cx, window, "comment-New-2").origin.x;
    assert!(
        old.origin.x + old.size.width <= new.origin.x,
        "the old note ends at {} and the new note starts at {}",
        old.origin.x + old.size.width,
        new.origin.x
    );
    assert!(
        new.origin.x >= right,
        "the new note starts at {} under the new column at {right}",
        new.origin.x
    );
}

#[gpui_kit::test]
fn a_comment_on_an_unchanged_line_stays_drawn_in_both_layouts(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let (_thread, repo) = repo_thread(cx, window, data.path());
    two_changes(cx, window, &repo);
    cx.simulate_window_resize(window, size(px(2000.), px(900.)));
    cx.run_until_parked();
    click(cx, window, "change-notes.txt");
    wait_until(cx, |cx| shows(cx, window, "comment-New-1"));
    click(cx, window, "review-split");
    wait_until(cx, |cx| !tops_differ(cx, window));

    // An unchanged line belongs to its new side, so its old half offers no comment.
    click(cx, window, "comment-Old-1");
    assert!(!shows(cx, window, "review-comment-input"));

    click(cx, window, "comment-New-1");
    wait_until(cx, |cx| shows(cx, window, "review-comment-input"));
    cx.simulate_input(window, "the line that stays");
    cx.run_until_parked();
    click(cx, window, "review-add-comment");
    assert_eq!(
        cx.update(|cx| review_read::review_note_sides(kagan.read(cx))),
        vec![(DiffSide::New, 1)]
    );
    wait_until(cx, |cx| shows(cx, window, "review-remove-0"));

    cx.simulate_keystrokes(window, &chord("ToggleSplit"));
    wait_until(cx, |cx| tops_differ(cx, window));
    assert!(shows(cx, window, "review-remove-0"));
}

#[gpui_kit::test]
fn a_narrow_pane_draws_inline_with_the_choice_kept(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let (_thread, repo) = repo_thread(cx, window, data.path());
    two_changes(cx, window, &repo);
    cx.simulate_window_resize(window, size(px(2000.), px(900.)));
    cx.run_until_parked();
    click(cx, window, "change-notes.txt");
    wait_until(cx, |cx| shows(cx, window, "comment-Old-2"));
    click(cx, window, "review-split");
    wait_until(cx, |cx| !tops_differ(cx, window));

    cx.simulate_window_resize(window, size(px(800.), px(720.)));
    cx.run_until_parked();
    wait_until(cx, |cx| tops_differ(cx, window));
    assert!(cx.update(|cx| review_read::review_split_choice(kagan.read(cx))));
    assert!(!shows(cx, window, "review-split"));
}

#[gpui_kit::test]
fn next_and_previous_change_move_the_same_way_in_both_layouts(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let (_thread, repo) = repo_thread(cx, window, data.path());
    two_changes(cx, window, &repo);
    cx.simulate_window_resize(window, size(px(2000.), px(900.)));
    cx.run_until_parked();
    click(cx, window, "change-notes.txt");
    wait_until(cx, |cx| shows(cx, window, "comment-Old-2"));
    click(cx, window, "review-split");
    wait_until(cx, |cx| !tops_differ(cx, window));
    assert_eq!(
        value_of(cx, window, "review-position").as_deref(),
        Some("2 changes")
    );
    for (step, want) in [
        ("NextHunk", "Change 1 of 2"),
        ("NextHunk", "Change 2 of 2"),
        ("PrevHunk", "Change 1 of 2"),
    ] {
        cx.simulate_keystrokes(window, &chord(step));
        cx.run_until_parked();
        assert_eq!(
            value_of(cx, window, "review-position").as_deref(),
            Some(want),
            "split, {step}"
        );
    }
    cx.simulate_keystrokes(window, &chord("ToggleSplit"));
    wait_until(cx, |cx| tops_differ(cx, window));
    for (step, want) in [("NextHunk", "Change 2 of 2"), ("PrevHunk", "Change 1 of 2")] {
        cx.simulate_keystrokes(window, &chord(step));
        cx.run_until_parked();
        assert_eq!(
            value_of(cx, window, "review-position").as_deref(),
            Some(want),
            "inline, {step}"
        );
    }
}
