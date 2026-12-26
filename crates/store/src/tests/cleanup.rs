use kg_domain::{
    Environment, EnvironmentId, EnvironmentProvider, EnvironmentStatus, EventKind, ProjectId, Role,
    Timestamp,
};
use std::collections::BTreeSet;
use std::path::PathBuf;

use super::{id, owned, store, thread};
use crate::Store;

fn personal(name: &str, path: &str) -> Environment {
    Environment {
        id: EnvironmentId(name.into()),
        project_id: ProjectId("prj_1".into()),
        path: PathBuf::from(path),
        status: EnvironmentStatus::Ready,
        provider: EnvironmentProvider::Personal,
        branch: None,
        base_branch: None,
        retire_at: None,
        error: None,
    }
}

fn message(text: &str) -> EventKind {
    EventKind::Message {
        role: Role::Agent,
        text: text.into(),
        message_id: None,
        origin: None,
        attachments: Vec::new(),
    }
}

fn archived(id: &str, at: i64) -> kg_domain::Thread {
    let mut record = thread(id, at);
    record.archived_at = Some(Timestamp(at));
    record
}

// A vacuum is the only thing that gives the pages a delete freed back to the file system.
#[test]
fn a_vacuum_gives_the_pages_a_delete_freed_back() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("kagan.sqlite3")).unwrap();
    store
        .put_project(&kg_domain::Project {
            id: ProjectId("prj_1".into()),
            kind: kg_domain::ProjectKind::Standard,
            name: "kagan".into(),
            path: PathBuf::from("/code/kagan"),
            git_remote_url: None,
            sort: 0,
            program: None,
        })
        .unwrap();
    store.put_thread(&thread("thr_1", 1)).unwrap();
    store
        .append_events(&id("thr_1"), Timestamp(2), [message(&"x".repeat(200_000))])
        .unwrap();
    let before = store.bytes().unwrap();

    store
        .delete_threads(&[id("thr_1")], Timestamp(3), &[])
        .unwrap();
    store.vacuum().unwrap();

    let after = store.bytes().unwrap();
    assert!(after < before, "the file kept {after} of {before} bytes");
    assert_eq!(store.thread(&id("thr_1")).unwrap(), None);
}

#[test]
fn one_batch_deletes_two_roots_that_share_a_personal_folder() {
    let mut store = store();
    let folder = personal("env_1", "/code/kagan/personal/shared");
    store.put_environment(&folder).unwrap();
    let mut first = thread("thr_1", 1);
    first.environment_id = Some(folder.id.clone());
    store.put_thread(&first).unwrap();
    let mut second = thread("thr_2", 2);
    second.environment_id = Some(folder.id.clone());
    store.put_thread(&second).unwrap();

    let roots = [id("thr_1"), id("thr_2")];
    let folders = store.personal_folders_of(&roots).unwrap();
    assert_eq!(
        folders,
        vec![
            (id("thr_1"), vec![folder.clone()]),
            (id("thr_2"), vec![folder.clone()])
        ],
        "one decision names the shared folder under each root that takes it"
    );

    let deleted = store
        .delete_threads(&roots, Timestamp(3), std::slice::from_ref(&folder.id))
        .unwrap();
    assert_eq!(deleted.len(), 2, "both threads go in one commit");
    assert_eq!(store.thread(&id("thr_1")).unwrap(), None);
    assert_eq!(store.thread(&id("thr_2")).unwrap(), None);
    assert_eq!(
        store.environment(&folder.id).unwrap().unwrap().status,
        EnvironmentStatus::Destroyed
    );
}

#[test]
fn a_batch_refuses_a_folder_the_question_did_not_name() {
    let mut store = store();
    let folder = personal("env_1", "/code/kagan/personal/shared");
    store.put_environment(&folder).unwrap();
    for (name, at) in [("thr_1", 1), ("thr_2", 2)] {
        let mut record = thread(name, at);
        record.environment_id = Some(folder.id.clone());
        store.put_thread(&record).unwrap();
    }

    let error = store
        .delete_threads(&[id("thr_1"), id("thr_2")], Timestamp(3), &[])
        .unwrap_err();

    assert!(matches!(error, crate::Error::Conflict(_)), "{error:?}");
    assert!(store.thread(&id("thr_1")).unwrap().is_some());
    assert!(store.thread(&id("thr_2")).unwrap().is_some());
    assert_eq!(
        store.environment(&folder.id).unwrap().unwrap().status,
        EnvironmentStatus::Ready
    );
}

#[test]
fn the_named_history_is_the_events_of_the_named_threads_only() {
    let mut store = store();
    store.put_thread(&archived("thr_1", 1)).unwrap();
    store.put_thread(&thread("thr_2", 2)).unwrap();
    let text = "a reply that the archived thread holds";
    store
        .append_events(&id("thr_1"), Timestamp(3), [message(text)])
        .unwrap();
    store
        .append_events(&id("thr_2"), Timestamp(4), [message(text)])
        .unwrap();

    let one = store
        .archived_history_bytes_in(&BTreeSet::from([id("thr_1")]))
        .unwrap();
    assert!(one > 0, "a named thread's history counts");
    let both = store
        .archived_history_bytes_in(&BTreeSet::from([id("thr_1"), id("thr_2")]))
        .unwrap();
    assert_eq!(both, one * 2, "naming counts the live thread too");
    assert_eq!(
        store.archived_history_bytes_in(&BTreeSet::new()).unwrap(),
        0,
        "naming nothing counts nothing"
    );
}

#[test]
fn personal_folders_of_names_the_folder_of_each_root_and_skips_a_shared_one() {
    let store = store();
    let first = personal("env_1", "/code/kagan/personal/one");
    let second = personal("env_2", "/code/kagan/personal/two");
    let shared = personal("env_3", "/code/kagan/personal/shared");
    for environment in [&first, &second, &shared] {
        store.put_environment(environment).unwrap();
    }
    let mut in_first = thread("thr_1", 1);
    in_first.environment_id = Some(first.id.clone());
    store.put_thread(&in_first).unwrap();
    let mut child = owned("thr_2", "thr_1", 2);
    child.environment_id = Some(second.id.clone());
    store.put_thread(&child).unwrap();
    let mut live = thread("thr_3", 3);
    live.environment_id = Some(shared.id.clone());
    store.put_thread(&live).unwrap();
    let mut also_live = thread("thr_4", 4);
    also_live.environment_id = Some(shared.id.clone());
    store.put_thread(&also_live).unwrap();

    let folders = store
        .personal_folders_of(&[id("thr_1"), id("thr_3")])
        .unwrap();

    assert_eq!(
        folders,
        vec![(id("thr_1"), vec![first, second]), (id("thr_3"), vec![])],
        "each root keeps its own folders, and a folder another thread uses is left out"
    );
}

#[test]
fn deleting_overlapping_roots_deduplicates_owned_threads_and_their_events() {
    let mut store = store();
    let folder = personal("env_1", "/code/kagan/personal/shared");
    store.put_environment(&folder).unwrap();
    let mut owner = thread("thr_owner", 1);
    owner.environment_id = Some(folder.id.clone());
    store.put_thread(&owner).unwrap();
    let mut child = owned("thr_child", "thr_owner", 2);
    child.environment_id = Some(folder.id.clone());
    store.put_thread(&child).unwrap();

    let roots = [id("thr_owner"), id("thr_child")];
    let folders = store.personal_folders_of(&roots).unwrap();
    assert_eq!(folders.len(), 2);
    let deleted = store
        .delete_threads(&roots, Timestamp(3), std::slice::from_ref(&folder.id))
        .unwrap();
    assert_eq!(
        deleted
            .iter()
            .map(|(event, _)| event.thread_id.clone())
            .collect::<BTreeSet<_>>(),
        [id("thr_owner"), id("thr_child")]
            .into_iter()
            .collect::<BTreeSet<_>>()
    );
    assert_eq!(store.thread(&id("thr_child")).unwrap(), None);
    assert_eq!(
        store.environment(&folder.id).unwrap().unwrap().status,
        EnvironmentStatus::Destroyed
    );
}
