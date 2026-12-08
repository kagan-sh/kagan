use gpui_kit::{TestAppContext, px, size};
use kg_core::Workspace;
use kg_domain::{Op, ThreadId, ThreadOp};

use super::approvals_waiting;
use super::{
    bounds_of, click, focused_of, label, open, press_key, run_shell, shows, thread_record,
    wait_until,
};

fn archive(cx: &mut TestAppContext, id: &ThreadId) {
    let task =
        cx.update(|cx| Workspace::dispatch(Op::Thread(ThreadOp::Archive { id: id.clone() }), cx));
    cx.foreground_executor().block_test(task).unwrap();
    cx.run_until_parked();
}

fn gone(cx: &mut TestAppContext, id: &ThreadId) -> bool {
    let task =
        cx.update(|cx| Workspace::dispatch(Op::Thread(ThreadOp::Get { id: id.clone() }), cx));
    cx.foreground_executor().block_test(task).is_err()
}

fn question(cx: &mut TestAppContext) -> (kg_domain::PendingInteractionId, String) {
    cx.update(|cx| {
        let approval = Workspace::global(cx)
            .read(cx)
            .approvals()
            .next()
            .expect("a question");
        (approval.id.clone(), approval.title.clone())
    })
}

fn answer(cx: &mut TestAppContext, option: &str) {
    let (id, _) = question(cx);
    let answered = cx.update(|cx| Workspace::answer_standalone(id, option.into(), cx));
    cx.foreground_executor().block_test(answered).unwrap();
    cx.run_until_parked();
}

#[gpui_kit::test]
fn the_archived_page_deletes_every_archived_thread_in_one_question(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let first = run_shell(cx);
    let second = run_shell(cx);
    archive(cx, &first);
    archive(cx, &second);
    click(cx, window, "archived");
    wait_until(cx, |cx| shows(cx, window, "archived-delete"));

    click(cx, window, "archived-delete");
    wait_until(cx, |cx| approvals_waiting(cx) == 1);
    let (_, asked) = question(cx);
    assert!(asked.contains("2 archived threads"), "{asked}");

    answer(cx, "approve");
    wait_until(cx, |cx| shows(cx, window, "archived-empty"));
    assert!(
        !shows(cx, window, "archived-delete"),
        "nothing left to delete"
    );
    assert!(gone(cx, &first) && gone(cx, &second));
}

#[gpui_kit::test]
fn an_empty_archived_page_draws_no_delete_button(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    archive(cx, &id);
    click(cx, window, "archived");
    wait_until(cx, |cx| shows(cx, window, "archived-delete"));

    click(cx, window, &format!("restore-{}", id.0));
    wait_until(cx, |cx| shows(cx, window, "archived-empty"));

    assert!(!shows(cx, window, "archived-delete"));
}

#[gpui_kit::test]
fn the_archived_page_says_it_is_freeing_space_while_the_file_shrinks(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let first = run_shell(cx);
    let second = run_shell(cx);
    archive(cx, &first);
    archive(cx, &second);
    let (released, held) = async_channel::bounded(1);
    cx.update(|cx| {
        Workspace::global(cx).update(cx, |workspace, _| workspace.hold_vacuum(held));
    });
    click(cx, window, "archived");
    wait_until(cx, |cx| shows(cx, window, "archived-delete"));
    click(cx, window, "archived-delete");
    wait_until(cx, |cx| approvals_waiting(cx) == 1);
    answer(cx, "approve");
    cx.run_until_parked();
    assert!(
        cx.update(|cx| Workspace::global(cx).read(cx).freeing_space()),
        "the delete is still running"
    );

    wait_until(cx, |cx| shows(cx, window, "archived-cleaning"));
    assert_eq!(label(cx, window, "archived-cleaning"), "Freeing space…");
    assert_eq!(
        focused_of(cx, window, "archived-close"),
        Some(true),
        "the keyboard moves to Close while the page is busy"
    );

    released.send_blocking(()).unwrap();
    wait_until(cx, |cx| shows(cx, window, "archived-empty"));
}

#[gpui_kit::test]
fn a_narrow_archived_page_keeps_the_note_clear_of_delete(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    for _ in 0..3 {
        let id = run_shell(cx);
        archive(cx, &id);
    }
    click(cx, window, "archived");
    wait_until(cx, |cx| shows(cx, window, "archived-delete"));

    cx.simulate_window_resize(window, size(px(680.), px(720.)));
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "archived-delete"));

    let delete = bounds_of(cx, window, "archived-delete");
    let note = bounds_of(cx, window, "archived-note");
    assert!(
        f32::from(delete.origin.x) + f32::from(delete.size.width) <= 680.,
        "the button stays inside a 680-point window: {delete:?}"
    );
    assert!(
        !note.intersects(&delete),
        "the note wraps instead of running under the button: {note:?} {delete:?}"
    );
}

#[gpui_kit::test]
fn tab_reaches_the_delete_and_escape_leaves_the_threads_alone(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    archive(cx, &id);
    click(cx, window, "archived");
    wait_until(cx, |cx| shows(cx, window, "archived-delete"));

    let mut reached = focused_of(cx, window, "archived-delete") == Some(true);
    for _ in 0..8 {
        if reached {
            break;
        }
        press_key(cx, window, "tab");
        cx.run_until_parked();
        reached = focused_of(cx, window, "archived-delete") == Some(true);
    }
    assert!(reached, "Tab never reached Delete archived…");

    press_key(cx, window, "enter");
    wait_until(cx, |cx| approvals_waiting(cx) == 1);
    press_key(cx, window, "escape");
    cx.run_until_parked();

    assert!(
        thread_record(cx, &id).archived_at.is_some(),
        "Escape deleted nothing"
    );
    assert_eq!(
        approvals_waiting(cx),
        1,
        "a question waits until the person answers it (decision 13)"
    );
    answer(cx, "decline");
    wait_until(cx, |cx| approvals_waiting(cx) == 0);
    assert!(
        thread_record(cx, &id).archived_at.is_some(),
        "Cancel deleted nothing"
    );
}
