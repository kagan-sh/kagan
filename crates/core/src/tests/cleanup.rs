use std::time::Duration;

use gpui_kit::TestAppContext;
use kg_domain::*;

use crate::Workspace;
use crate::thread::archive::room_to_vacuum;

#[cfg(unix)]
use super::refused_worktree;
use super::{
    Fixture, environment_of, op, pending_delete, personal_run, program, started_personal, thread,
};

// The `kg thread delete-archived` op, read from its wire shape so the test names no new API.
fn delete_archived() -> Op {
    serde_json::from_value(serde_json::json!({"thread": "delete-archived"}))
        .expect("delete-archived is an op")
}

// A run of the test program under a title the delete question can name.
fn titled(fixture: &Fixture, title: &str) -> Op {
    let Op::Thread(ThreadOp::Run(mut run)) = fixture.run(program()) else {
        panic!("a run")
    };
    run.title = Some(title.into());
    Op::Thread(ThreadOp::Run(run))
}

// The named-threads delete, read from its wire shape so the test names no new API.
fn delete_archived_many(ids: &[ThreadId]) -> Op {
    serde_json::from_value(serde_json::json!({
        "thread": {"delete-archived-many": {"ids": ids}}
    }))
    .expect("delete-archived-many is an op")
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

// A restore made while the delete question waits leaves that thread out, and the question is asked
// again with the set it now names, so the words on screen are never the ones for the old set.
#[gpui_kit::test]
async fn a_restore_while_the_delete_waits_asks_again_with_the_new_set(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let OpResult::Thread(kept) = op(titled(&fixture, "Kept"), cx).await.unwrap() else {
        panic!("a thread")
    };
    let OpResult::Thread(gone) = op(titled(&fixture, "Gone"), cx).await.unwrap() else {
        panic!("a thread")
    };
    archive(&kept.id, cx).await;
    archive(&gone.id, cx).await;

    let deleting = cx.update(|cx| Workspace::dispatch(delete_archived(), cx));
    cx.run_until_parked();
    let (first, question) = pending_delete(cx);
    assert!(question.contains("2 archived threads"), "{question}");

    op(
        Op::Thread(ThreadOp::Unarchive {
            id: kept.id.clone(),
        }),
        cx,
    )
    .await
    .unwrap();
    cx.run_until_parked();

    let (second, question) = pending_delete(cx);
    assert_ne!(second, first, "the question for the old set is gone");
    assert!(question.contains("1 archived thread"), "{question}");
    assert!(
        !question.contains("Kept"),
        "the restored thread is not named: {question}"
    );
    assert!(
        question.contains("Gone"),
        "the archived thread is named: {question}"
    );

    cx.update(|cx| Workspace::answer_standalone(second, "approve".into(), cx))
        .await
        .unwrap();
    let OpResult::Text(result) = deleting.await.unwrap() else {
        panic!("a result line")
    };
    assert!(result.contains("Deleted 1 archived thread"), "{result}");
    assert!(
        op(Op::Thread(ThreadOp::Get { id: kept.id }), cx)
            .await
            .is_ok(),
        "the restored thread was deleted"
    );
    assert!(
        op(Op::Thread(ThreadOp::Get { id: gone.id }), cx)
            .await
            .is_err(),
        "the archived thread was kept"
    );
}

// The named-threads delete asks once with the set it names and removes only it: the thread the
// question does not name stays archived.
#[gpui_kit::test]
async fn delete_archived_many_removes_only_the_named_threads(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let OpResult::Thread(kept) = op(titled(&fixture, "Kept"), cx).await.unwrap() else {
        panic!("a thread")
    };
    let OpResult::Thread(gone) = op(titled(&fixture, "Gone"), cx).await.unwrap() else {
        panic!("a thread")
    };
    archive(&kept.id, cx).await;
    archive(&gone.id, cx).await;

    let deleting = cx
        .update(|cx| Workspace::dispatch(delete_archived_many(std::slice::from_ref(&gone.id)), cx));
    cx.run_until_parked();
    let (approval, question) = pending_delete(cx);
    assert!(question.contains("1 archived thread"), "{question}");
    assert!(question.contains("Gone"), "{question}");
    assert!(!question.contains("Kept"), "{question}");
    assert!(question.contains("of history"), "{question}");

    cx.update(|cx| Workspace::answer_standalone(approval, "approve".into(), cx))
        .await
        .unwrap();
    let OpResult::Text(result) = deleting.await.unwrap() else {
        panic!("a result line")
    };
    assert!(result.contains("Deleted 1 archived thread"), "{result}");
    assert!(
        op(Op::Thread(ThreadOp::Get { id: kept.id }), cx)
            .await
            .is_ok(),
        "the unnamed thread was deleted"
    );
    assert!(
        op(Op::Thread(ThreadOp::Get { id: gone.id }), cx)
            .await
            .is_err(),
        "the named thread was kept"
    );
}

// Naming an owner deletes its archived dependents with it, and the question names them: the delete
// never takes a thread apart from the tree its question names.
#[gpui_kit::test]
async fn delete_archived_many_takes_the_named_owners_archived_dependents(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let OpResult::Thread(owner) = op(titled(&fixture, "Owner"), cx).await.unwrap() else {
        panic!("a thread")
    };
    let Op::Thread(ThreadOp::Run(mut run)) = fixture.run(program()) else {
        panic!("a run")
    };
    run.title = Some("Child".into());
    run.lifecycle_owner_thread_id = Some(owner.id.clone());
    let OpResult::Thread(child) = op(Op::Thread(ThreadOp::Run(run)), cx).await.unwrap() else {
        panic!("a thread")
    };
    archive(&owner.id, cx).await;
    assert!(thread(&child.id, cx).await.archived_at.is_some());

    let deleting = cx.update(|cx| {
        Workspace::dispatch(delete_archived_many(std::slice::from_ref(&owner.id)), cx)
    });
    cx.run_until_parked();
    let (approval, question) = pending_delete(cx);
    assert!(question.contains("2 archived threads"), "{question}");
    assert!(question.contains("Owner"), "{question}");
    assert!(question.contains("Child"), "{question}");

    cx.update(|cx| Workspace::answer_standalone(approval, "approve".into(), cx))
        .await
        .unwrap();
    let OpResult::Text(result) = deleting.await.unwrap() else {
        panic!("a result line")
    };
    assert!(result.contains("Deleted 2 archived threads"), "{result}");
    assert!(
        op(Op::Thread(ThreadOp::Get { id: owner.id }), cx)
            .await
            .is_err(),
        "the named owner was kept"
    );
    assert!(
        op(Op::Thread(ThreadOp::Get { id: child.id }), cx)
            .await
            .is_err(),
        "the unnamed dependent was kept"
    );
}

// Ids that name nothing archived end the delete with no question: a stale selection deletes nothing.
#[gpui_kit::test]
async fn delete_archived_many_with_nothing_archived_asks_nothing(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let OpResult::Thread(live) = op(titled(&fixture, "Live"), cx).await.unwrap() else {
        panic!("a thread")
    };
    let OpResult::Text(result) = op(
        delete_archived_many(&[live.id.clone(), ThreadId("thr_missing".into())]),
        cx,
    )
    .await
    .unwrap() else {
        panic!("a result line")
    };
    assert_eq!(result, "No archived threads.");
    assert!(
        op(Op::Thread(ThreadOp::Get { id: live.id }), cx)
            .await
            .is_ok(),
        "the unarchived thread was deleted"
    );
}

// Naming a live owner must not delete its archived child: only archived threads the question names
// go, and an unarchived id is ignored before its dependents expand.
#[gpui_kit::test]
async fn delete_archived_many_naming_a_live_owner_keeps_its_archived_child(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new(cx).await;
    let OpResult::Thread(owner) = op(titled(&fixture, "Owner"), cx).await.unwrap() else {
        panic!("a thread")
    };
    let Op::Thread(ThreadOp::Run(mut run)) = fixture.run(program()) else {
        panic!("a run")
    };
    run.title = Some("Child".into());
    run.lifecycle_owner_thread_id = Some(owner.id.clone());
    let OpResult::Thread(child) = op(Op::Thread(ThreadOp::Run(run)), cx).await.unwrap() else {
        panic!("a thread")
    };
    archive(&child.id, cx).await;
    assert!(thread(&owner.id, cx).await.archived_at.is_none());

    let OpResult::Text(result) = op(delete_archived_many(std::slice::from_ref(&owner.id)), cx)
        .await
        .unwrap()
    else {
        panic!("a result line")
    };
    assert_eq!(result, "No archived threads.");
    assert!(
        op(Op::Thread(ThreadOp::Get { id: owner.id }), cx)
            .await
            .is_ok(),
        "the live owner was deleted"
    );
    assert!(
        thread(&child.id, cx).await.archived_at.is_some(),
        "the archived child was deleted"
    );
}

// A personal folder shared with a live thread is not doomed while the question waits: archiving
// the live thread makes it doomed, so the delete asks again with the folder it now names.
#[gpui_kit::test]
async fn a_shared_folder_doomed_while_the_delete_waits_asks_again_with_the_folder(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::personal(cx).await;
    let (first, environment_id) = started_personal(&fixture, cx).await;
    let folder = environment_of(&environment_id, cx).await.path;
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

    let deleting = cx.update(|cx| Workspace::dispatch(delete_archived(), cx));
    cx.run_until_parked();
    let (asked, question) = pending_delete(cx);
    assert!(question.contains("1 archived thread"), "{question}");
    assert!(
        !question.contains(&folder.display().to_string()),
        "{question}"
    );

    archive(&second.id, cx).await;
    cx.run_until_parked();

    let (again, renamed) = pending_delete(cx);
    assert_ne!(again, asked, "the question for the old set is gone");
    assert!(renamed.contains("2 archived threads"), "{renamed}");
    assert!(renamed.contains(&folder.display().to_string()), "{renamed}");
    cx.update(|cx| Workspace::answer_standalone(again, "approve".into(), cx))
        .await
        .unwrap();
    deleting.await.unwrap();
    assert!(!folder.exists(), "the personal folder is removed");
}

// A refused worktree removal no longer refuses the whole delete: the clean threads go, the refused
// tree stays archived and the question names it, and only an all-refused set still errors.
#[cfg(unix)]
#[gpui_kit::test]
async fn delete_archived_keeps_the_refused_trees_and_deletes_the_rest(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (kept, _) = refused_worktree(&fixture, cx).await;
    let OpResult::Thread(gone) = op(titled(&fixture, "Gone"), cx).await.unwrap() else {
        panic!("a thread")
    };
    archive(&gone.id, cx).await;

    let deleting = cx.update(|cx| Workspace::dispatch(delete_archived(), cx));
    cx.run_until_parked();
    let (approval, question) = pending_delete(cx);
    assert!(question.contains("1 archived thread"), "{question}");
    assert!(question.contains("Gone"), "{question}");
    assert!(
        question.contains("1 thread with a kept worktree stays archived."),
        "{question}"
    );

    cx.update(|cx| Workspace::answer_standalone(approval, "approve".into(), cx))
        .await
        .unwrap();
    let OpResult::Text(result) = deleting.await.unwrap() else {
        panic!("a result line")
    };
    assert!(result.contains("Deleted 1 archived thread"), "{result}");
    assert!(
        result.contains("1 thread with a kept worktree stays archived."),
        "{result}"
    );
    assert!(
        op(Op::Thread(ThreadOp::Get { id: gone.id }), cx)
            .await
            .is_err(),
        "the clean thread was kept"
    );
    assert!(
        thread(&kept, cx).await.archived_at.is_some(),
        "the refused thread was deleted"
    );

    let refused = cx.update(|cx| Workspace::dispatch(delete_archived(), cx));
    cx.run_until_parked();
    let error = refused.await.unwrap_err();
    assert!(
        error.to_string().contains("remove the worktree again"),
        "{error}"
    );
    cx.read(|cx| {
        assert_eq!(
            Workspace::global(cx).read(cx).approvals().count(),
            0,
            "it refuses before asking"
        );
    });
    drop(fixture);
}

// Unarchiving the refused tree while the delete question waits drops the kept count, so the
// delete asks again with the set it now names instead of deleting under the old words.
#[cfg(unix)]
#[gpui_kit::test]
async fn unarchiving_the_refused_tree_while_the_delete_waits_asks_again(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (kept, _) = refused_worktree(&fixture, cx).await;
    let OpResult::Thread(gone) = op(titled(&fixture, "Gone"), cx).await.unwrap() else {
        panic!("a thread")
    };
    archive(&gone.id, cx).await;

    let deleting = cx.update(|cx| Workspace::dispatch(delete_archived(), cx));
    cx.run_until_parked();
    let (asked, question) = pending_delete(cx);
    assert!(question.contains("1 archived thread"), "{question}");
    assert!(
        question.contains("1 thread with a kept worktree stays archived."),
        "{question}"
    );

    op(Op::Thread(ThreadOp::Unarchive { id: kept.clone() }), cx)
        .await
        .unwrap();
    cx.run_until_parked();

    let (again, renamed) = pending_delete(cx);
    assert_ne!(again, asked, "the question for the old set is gone");
    assert!(renamed.contains("1 archived thread"), "{renamed}");
    assert!(
        !renamed.contains("kept worktree"),
        "the unarchived tree is still named: {renamed}"
    );
    cx.update(|cx| Workspace::answer_standalone(again, "approve".into(), cx))
        .await
        .unwrap();
    let OpResult::Text(result) = deleting.await.unwrap() else {
        panic!("a result line")
    };
    assert!(result.contains("Deleted 1 archived thread"), "{result}");
    assert!(
        !result.contains("kept worktree"),
        "the answer still names a kept tree: {result}"
    );
    drop(fixture);
}

// The named-threads delete partitions around a refused worktree too: the clean thread goes, the
// refused tree stays archived, and naming only the refused tree refuses before asking.
#[cfg(unix)]
#[gpui_kit::test]
async fn delete_archived_many_partitions_around_a_refused_worktree(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (kept, _) = refused_worktree(&fixture, cx).await;
    let OpResult::Thread(gone) = op(titled(&fixture, "Gone"), cx).await.unwrap() else {
        panic!("a thread")
    };
    archive(&gone.id, cx).await;

    let deleting = cx.update(|cx| {
        Workspace::dispatch(delete_archived_many(&[kept.clone(), gone.id.clone()]), cx)
    });
    cx.run_until_parked();
    let (approval, question) = pending_delete(cx);
    assert!(question.contains("Gone"), "{question}");
    assert!(
        question.contains("1 thread with a kept worktree stays archived."),
        "{question}"
    );
    cx.update(|cx| Workspace::answer_standalone(approval, "approve".into(), cx))
        .await
        .unwrap();
    let OpResult::Text(result) = deleting.await.unwrap() else {
        panic!("a result line")
    };
    assert!(result.contains("Deleted 1 archived thread"), "{result}");
    assert!(
        thread(&kept, cx).await.archived_at.is_some(),
        "the refused thread was deleted"
    );
    assert!(
        op(Op::Thread(ThreadOp::Get { id: gone.id }), cx)
            .await
            .is_err(),
        "the clean thread was kept"
    );

    let refused = cx.update(|cx| Workspace::dispatch(delete_archived_many(&[kept]), cx));
    cx.run_until_parked();
    let error = refused.await.unwrap_err();
    assert!(
        error.to_string().contains("remove the worktree again"),
        "{error}"
    );
    cx.read(|cx| {
        assert_eq!(
            Workspace::global(cx).read(cx).approvals().count(),
            0,
            "it refuses before asking"
        );
    });
    drop(fixture);
}

// An archive made while the delete question waits adds a thread the words do not name, so the
// question is asked again: the delete never removes a thread its question did not name.
#[gpui_kit::test]
async fn an_archive_while_the_delete_waits_asks_again_with_the_new_set(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let OpResult::Thread(first) = op(titled(&fixture, "First"), cx).await.unwrap() else {
        panic!("a thread")
    };
    let OpResult::Thread(second) = op(titled(&fixture, "Second"), cx).await.unwrap() else {
        panic!("a thread")
    };
    archive(&first.id, cx).await;

    let deleting = cx.update(|cx| Workspace::dispatch(delete_archived(), cx));
    cx.run_until_parked();
    let (asked, question) = pending_delete(cx);
    assert!(question.contains("1 archived thread"), "{question}");

    archive(&second.id, cx).await;
    cx.run_until_parked();

    let (again, question) = pending_delete(cx);
    assert_ne!(again, asked, "the question for the old set is gone");
    assert!(question.contains("2 archived threads"), "{question}");
    cx.update(|cx| Workspace::answer_standalone(again, "decline".into(), cx))
        .await
        .unwrap();
    assert!(deleting.await.is_err(), "Cancel deleted nothing");
    for id in [first.id, second.id] {
        assert!(thread(&id, cx).await.archived_at.is_some(), "it stays");
    }
}

// A restore and an archive of the same thread, made while the delete question waits, leave the set
// as it was. The question was withdrawn, not declined: the delete asks again and deletes on approval.
#[gpui_kit::test]
async fn a_restore_and_an_archive_back_to_the_same_set_asks_again_instead_of_declining(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new(cx).await;
    let OpResult::Thread(kept) = op(titled(&fixture, "Kept"), cx).await.unwrap() else {
        panic!("a thread")
    };
    let OpResult::Thread(gone) = op(titled(&fixture, "Gone"), cx).await.unwrap() else {
        panic!("a thread")
    };
    archive(&kept.id, cx).await;
    archive(&gone.id, cx).await;

    let deleting = cx.update(|cx| Workspace::dispatch(delete_archived(), cx));
    cx.run_until_parked();
    let (asked, _) = pending_delete(cx);

    op(
        Op::Thread(ThreadOp::Unarchive {
            id: kept.id.clone(),
        }),
        cx,
    )
    .await
    .unwrap();
    archive(&kept.id, cx).await;
    cx.run_until_parked();

    let (again, question) = pending_delete(cx);
    assert_ne!(again, asked, "the withdrawn question is still open");
    assert!(question.contains("2 archived threads"), "{question}");
    cx.update(|cx| Workspace::answer_standalone(again, "approve".into(), cx))
        .await
        .unwrap();
    let OpResult::Text(result) = deleting.await.unwrap() else {
        panic!("the delete ends with a text result")
    };
    assert!(result.contains("Deleted 2 archived threads"), "{result}");
}

// A restore that leaves nothing archived ends the delete: no question waits, and the op says so.
#[gpui_kit::test]
async fn a_restore_that_leaves_nothing_archived_ends_the_delete(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let OpResult::Thread(only) = op(fixture.run(program()), cx).await.unwrap() else {
        panic!("a thread")
    };
    archive(&only.id, cx).await;

    let deleting = cx.update(|cx| Workspace::dispatch(delete_archived(), cx));
    cx.run_until_parked();
    let (asked, question) = pending_delete(cx);
    assert!(question.contains("1 archived thread"), "{question}");

    op(
        Op::Thread(ThreadOp::Unarchive {
            id: only.id.clone(),
        }),
        cx,
    )
    .await
    .unwrap();
    cx.run_until_parked();

    assert_eq!(
        cx.read(|cx| Workspace::global(cx).read(cx).approvals().count()),
        0,
        "a question still waits for a set that is empty"
    );
    let OpResult::Text(result) = deleting.await.unwrap() else {
        panic!("a result line")
    };
    assert!(result.contains("No archived threads"), "{result}");
    assert!(
        !cx.read(|cx| Workspace::global(cx)
            .read(cx)
            .approvals()
            .any(|approval| { approval.id == asked })),
        "the withdrawn question is gone"
    );
    assert!(thread(&only.id, cx).await.archived_at.is_none());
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
