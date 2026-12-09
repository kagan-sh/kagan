use std::time::Duration;

use gpui_kit::TestAppContext;
use kg_domain::*;

use crate::Workspace;
use crate::thread::archive::room_to_vacuum;

use super::{
    Fixture, environment_of, op, pending_delete, personal_run, program, started_personal, thread,
};

// The `kg thread delete-archived` op, read from its wire shape so the test names no new API.
fn delete_archived() -> Op {
    serde_json::from_value(serde_json::json!({"thread": "delete-archived"}))
        .expect("delete-archived is an op")
}

async fn archive(id: &ThreadId, cx: &mut TestAppContext) {
    op(Op::Thread(ThreadOp::Archive { id: id.clone() }), cx)
        .await
        .unwrap();
}

async fn preference(key: &str, value: serde_json::Value, cx: &mut TestAppContext) {
    op(
        Op::Preference(PreferenceOp::Set {
            key: key.into(),
            value,
        }),
        cx,
    )
    .await
    .unwrap();
}

// Ages the thread's archive by writing the time the sweep reads, because advancing the test clock
// two days would run the one-second sweep 172,800 times.
async fn archived_days_ago(
    fixture: Fixture,
    id: &ThreadId,
    days: i64,
    cx: &mut TestAppContext,
) -> Fixture {
    let id = id.clone();
    fixture
        .restart(cx, move |store| {
            let mut record = store.thread(&id).unwrap().expect("an archived thread");
            let at = record.archived_at.map_or(0, |at| at.0);
            record.archived_at = Some(Timestamp(at - days * 86_400_000));
            store.put_thread(&record).unwrap();
        })
        .await
}

#[gpui_kit::test]
async fn deleting_the_archived_threads_asks_once_with_the_count_the_history_and_the_folder(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::personal(cx).await;
    let (personal_thread, environment_id) = started_personal(&fixture, cx).await;
    let folder = environment_of(&environment_id, cx).await.path;
    std::fs::write(folder.join("valuable-note.txt"), "keep me").unwrap();
    let OpResult::Thread(other) = op(fixture.run(program()), cx).await.unwrap() else {
        panic!("a thread")
    };
    archive(&personal_thread, cx).await;
    archive(&other.id, cx).await;

    let deleting = cx.update(|cx| Workspace::dispatch(delete_archived(), cx));
    cx.run_until_parked();
    let (approval, question) = pending_delete(cx);
    assert!(question.contains("2 archived threads"), "{question}");
    assert!(question.contains("of history"), "{question}");
    assert!(
        question.contains(&folder.display().to_string()),
        "{question}"
    );
    assert!(question.contains("valuable-note.txt"), "{question}");

    cx.update(|cx| Workspace::answer_standalone(approval, "decline".into(), cx))
        .await
        .unwrap();
    let error = deleting.await.unwrap_err();
    assert!(error.to_string().contains("declined"), "{error}");
    assert!(thread(&personal_thread, cx).await.archived_at.is_some());
    assert!(thread(&other.id, cx).await.archived_at.is_some());
    assert_eq!(
        std::fs::read_to_string(folder.join("valuable-note.txt")).unwrap(),
        "keep me"
    );
}

#[gpui_kit::test]
async fn deleting_the_archived_threads_removes_them_and_says_what_it_freed(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::personal(cx).await;
    let (personal_thread, environment_id) = started_personal(&fixture, cx).await;
    let folder = environment_of(&environment_id, cx).await.path;
    std::fs::write(folder.join("valuable-note.txt"), "gone soon").unwrap();
    let OpResult::Thread(other) = op(fixture.run(program()), cx).await.unwrap() else {
        panic!("a thread")
    };
    archive(&personal_thread, cx).await;
    archive(&other.id, cx).await;

    let deleting = cx.update(|cx| Workspace::dispatch(delete_archived(), cx));
    cx.run_until_parked();
    let (approval, _) = pending_delete(cx);
    cx.update(|cx| Workspace::answer_standalone(approval, "approve".into(), cx))
        .await
        .unwrap();
    let OpResult::Text(result) = deleting.await.unwrap() else {
        panic!("a result line")
    };
    assert!(result.contains("Deleted 2 archived threads"), "{result}");
    assert!(result.contains("The file is now"), "{result}");
    assert!(
        op(
            Op::Thread(ThreadOp::Get {
                id: personal_thread
            }),
            cx
        )
        .await
        .is_err()
    );
    assert!(
        op(Op::Thread(ThreadOp::Get { id: other.id }), cx)
            .await
            .is_err()
    );
    assert!(!folder.exists(), "the personal folder is removed");
}

// Two archived threads that share one personal folder: the folder is named in the question and
// removed once, and neither delete finds a folder the question did not name.
#[gpui_kit::test]
async fn deleting_two_threads_in_one_personal_folder_takes_both_and_names_the_folder(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::personal(cx).await;
    let (first, environment_id) = started_personal(&fixture, cx).await;
    let folder = environment_of(&environment_id, cx).await.path;
    std::fs::write(folder.join("valuable-note.txt"), "gone soon").unwrap();
    let OpResult::Thread(second) = op(
        personal_run(
            &fixture,
            "again",
            EnvironmentSpec::Reuse {
                environment_id: environment_id.clone(),
            },
        ),
        cx,
    )
    .await
    .unwrap() else {
        panic!("a thread")
    };
    archive(&first, cx).await;
    archive(&second.id, cx).await;

    let deleting = cx.update(|cx| Workspace::dispatch(delete_archived(), cx));
    cx.run_until_parked();
    let (approval, question) = pending_delete(cx);
    assert!(
        question.contains(&folder.display().to_string()),
        "the question names the shared personal folder: {question}"
    );
    cx.update(|cx| Workspace::answer_standalone(approval, "approve".into(), cx))
        .await
        .unwrap();
    let OpResult::Text(result) = deleting.await.unwrap() else {
        panic!("a result line")
    };
    assert!(result.contains("Deleted 2 archived threads"), "{result}");
    for id in [first, second.id] {
        assert!(
            op(Op::Thread(ThreadOp::Get { id }), cx).await.is_err(),
            "the thread is gone"
        );
    }
    assert!(!folder.exists(), "the personal folder is removed");
}

#[gpui_kit::test]
async fn the_age_limit_keeps_the_threads_that_share_a_personal_folder(cx: &mut TestAppContext) {
    let fixture = Fixture::personal(cx).await;
    let (first, environment_id) = started_personal(&fixture, cx).await;
    let folder = environment_of(&environment_id, cx).await.path;
    std::fs::write(folder.join("valuable-note.txt"), "keep me").unwrap();
    let OpResult::Thread(second) = op(
        personal_run(
            &fixture,
            "again",
            EnvironmentSpec::Reuse {
                environment_id: environment_id.clone(),
            },
        ),
        cx,
    )
    .await
    .unwrap() else {
        panic!("a thread")
    };
    archive(&first, cx).await;
    archive(&second.id, cx).await;
    let fixture = archived_days_ago(fixture, &first, 2, cx).await;
    let fixture = archived_days_ago(fixture, &second.id, 2, cx).await;
    preference("delete-archived", serde_json::json!(true), cx).await;
    preference("delete-archived-days", serde_json::json!(1), cx).await;

    cx.executor().advance_clock(Duration::from_secs(2));
    cx.run_until_parked();

    let store = kg_store::Store::open(fixture.dir.path().join("kagan.sqlite3")).unwrap();
    for id in [first, second.id] {
        assert!(
            store
                .thread(&id)
                .unwrap()
                .is_some_and(|thread| thread.archived_at.is_some()),
            "the thread stays archived"
        );
    }
    assert_eq!(
        std::fs::read_to_string(folder.join("valuable-note.txt")).unwrap(),
        "keep me"
    );
    drop(fixture);
}

#[gpui_kit::test]
async fn deleting_archived_threads_with_none_left_says_so(cx: &mut TestAppContext) {
    let _fixture = Fixture::new(cx).await;
    let OpResult::Text(result) = op(delete_archived(), cx).await.unwrap() else {
        panic!("a result line")
    };
    assert!(result.contains("No archived threads"), "{result}");
    assert_eq!(
        cx.read(|cx| Workspace::global(cx).read(cx).approvals().count()),
        0,
        "nothing was asked"
    );
}

#[gpui_kit::test]
async fn the_age_limit_is_off_until_the_person_turns_it_on(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let OpResult::Thread(started) = op(fixture.run(program()), cx).await.unwrap() else {
        panic!("a thread")
    };
    archive(&started.id, cx).await;
    let fixture = archived_days_ago(fixture, &started.id, 400, cx).await;

    cx.executor().advance_clock(Duration::from_secs(2));
    cx.run_until_parked();

    assert!(thread(&started.id, cx).await.archived_at.is_some());
    drop(fixture);
}

#[gpui_kit::test]
async fn the_age_limit_deletes_what_is_older_than_it_and_keeps_the_rest(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let OpResult::Thread(old) = op(fixture.run(program()), cx).await.unwrap() else {
        panic!("a thread")
    };
    let OpResult::Thread(young) = op(fixture.run(program()), cx).await.unwrap() else {
        panic!("a thread")
    };
    archive(&old.id, cx).await;
    archive(&young.id, cx).await;
    let fixture = archived_days_ago(fixture, &old.id, 2, cx).await;
    preference("delete-archived", serde_json::json!(true), cx).await;
    preference("delete-archived-days", serde_json::json!(1), cx).await;

    cx.executor().advance_clock(Duration::from_secs(2));
    cx.run_until_parked();

    assert!(
        op(Op::Thread(ThreadOp::Get { id: old.id }), cx)
            .await
            .is_err(),
        "a thread archived two days ago is gone"
    );
    assert!(
        thread(&young.id, cx).await.archived_at.is_some(),
        "a thread archived now stays"
    );
    drop(fixture);
}

#[gpui_kit::test]
async fn the_age_limit_never_destroys_a_personal_folder(cx: &mut TestAppContext) {
    let fixture = Fixture::personal(cx).await;
    let (started, environment_id) = started_personal(&fixture, cx).await;
    let folder = environment_of(&environment_id, cx).await.path;
    std::fs::write(folder.join("valuable-note.txt"), "keep me").unwrap();
    archive(&started, cx).await;
    let fixture = archived_days_ago(fixture, &started, 30, cx).await;
    preference("delete-archived", serde_json::json!(true), cx).await;
    preference("delete-archived-days", serde_json::json!(1), cx).await;

    cx.executor().advance_clock(Duration::from_secs(2));
    cx.run_until_parked();

    assert!(
        thread(&started, cx).await.archived_at.is_some(),
        "the thread stays archived"
    );
    assert_eq!(
        std::fs::read_to_string(folder.join("valuable-note.txt")).unwrap(),
        "keep me"
    );
    drop(fixture);
}

#[gpui_kit::test]
async fn the_archived_delete_takes_a_chat_thread_too(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = super::acp::Agent::new(&["ses_chat"], &[]);
    let chat = super::acp::started(&fixture, &agent, cx).await;
    archive(&chat, cx).await;

    let deleting = cx.update(|cx| Workspace::dispatch(delete_archived(), cx));
    cx.run_until_parked();
    let (approval, question) = pending_delete(cx);
    assert!(question.contains("1 archived thread"), "{question}");
    cx.update(|cx| Workspace::answer_standalone(approval, "approve".into(), cx))
        .await
        .unwrap();
    deleting.await.unwrap();

    assert!(
        op(Op::Thread(ThreadOp::Get { id: chat }), cx)
            .await
            .is_err()
    );
}

#[test]
fn a_vacuum_needs_free_disk_the_size_of_the_file() {
    assert!(!room_to_vacuum(2_000_000_000, Some(1_999_999_999)));
    assert!(room_to_vacuum(2_000_000_000, Some(2_000_000_000)));
    assert!(room_to_vacuum(0, Some(0)));
    assert!(
        room_to_vacuum(2_000_000_000, None),
        "a disk size it cannot read is tried, not refused"
    );
}
