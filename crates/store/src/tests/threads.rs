use kg_domain::{
    Conversation, Cursor, EventKind, ForkSource, Forks, Order, PluginId, ProjectId, Section,
    SectionId, Thread, ThreadId, ThreadStatus, Timestamp,
};
use serde_json::json;

use super::{id, owned, sorted, store, thread};
use crate::store::{Seed, SeqRange};
use crate::{Error, Store};

fn ready_environment(store: &Store) -> kg_domain::Environment {
    let environment = kg_domain::Environment {
        id: kg_domain::EnvironmentId("env_1".into()),
        project_id: ProjectId("prj_1".into()),
        path: "/code/kagan".into(),
        status: kg_domain::EnvironmentStatus::Ready,
        provider: kg_domain::EnvironmentProvider::Project,
        branch: None,
        base_branch: None,
        retire_at: Some(Timestamp(99)),
        error: None,
    };
    store.put_environment(&environment).unwrap();
    environment
}

#[test]
fn a_created_thread_arrives_with_its_metadata_and_events() {
    let mut store = store();
    let environment = ready_environment(&store);
    let record = Thread {
        environment_id: Some(environment.id.clone()),
        ..thread("thr_1", 7)
    };
    let metadata = kg_domain::Metadata {
        plugin_id: PluginId("dev.test".into()),
        value: json!({"role": "worker"}),
    };
    let events = store
        .create_thread(
            &record,
            Some(&metadata),
            [EventKind::Created, EventKind::TurnStarted],
            None,
        )
        .unwrap();
    assert_eq!(events.len(), 2);
    assert_eq!(events[1].at, Timestamp(7));
    assert_eq!(store.thread(&record.id).unwrap(), Some(record.clone()));
    assert_eq!(
        store
            .thread_metadata(&record.id, &metadata.plugin_id)
            .unwrap(),
        Some(metadata.value)
    );
    assert_eq!(
        store
            .environment(&environment.id)
            .unwrap()
            .unwrap()
            .retire_at,
        None
    );
}

#[test]
fn a_failed_creation_rolls_back_the_thread_metadata_events_and_retirement() {
    let mut store = store();
    let environment = ready_environment(&store);
    let record = Thread {
        environment_id: Some(environment.id.clone()),
        ..thread("thr_1", 7)
    };
    let metadata = kg_domain::Metadata {
        plugin_id: PluginId("dev.test".into()),
        value: json!({"role": "worker"}),
    };
    store
        .conn
        .execute_batch(
            "CREATE TRIGGER refuse_second_event BEFORE INSERT ON events WHEN NEW.seq = 2
         BEGIN SELECT RAISE(ABORT, 'event write failed'); END;",
        )
        .unwrap();
    assert!(
        store
            .create_thread(
                &record,
                Some(&metadata),
                [EventKind::Created, EventKind::TurnStarted],
                None
            )
            .is_err()
    );
    assert!(store.thread(&record.id).unwrap().is_none());
    assert!(
        store
            .thread_metadata(&record.id, &metadata.plugin_id)
            .unwrap()
            .is_none()
    );
    assert!(
        store
            .events(&record.id, SeqRange::ALL, None, Order::Asc, None)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        store.environment(&environment.id).unwrap(),
        Some(environment)
    );
    store
        .conn
        .execute_batch("DROP TRIGGER refuse_second_event")
        .unwrap();
    let events = store
        .create_thread(&record, Some(&metadata), [EventKind::Created], None)
        .unwrap();
    assert_eq!(events[0].seq, 1);
}

#[test]
fn creation_refuses_an_environment_that_is_not_ready_or_in_the_project() {
    let mut store = store();
    let mut environment = ready_environment(&store);
    let record = Thread {
        environment_id: Some(environment.id.clone()),
        ..thread("thr_1", 7)
    };
    environment.status = kg_domain::EnvironmentStatus::Destroyed;
    store.put_environment(&environment).unwrap();
    assert!(
        store
            .create_thread(&record, None, [EventKind::Created], None)
            .is_err()
    );
    environment.status = kg_domain::EnvironmentStatus::Ready;
    store.put_environment(&environment).unwrap();
    let other = Thread {
        project_id: ProjectId("prj_other".into()),
        ..record.clone()
    };
    assert!(
        store
            .create_thread(&other, None, [EventKind::Created], None)
            .is_err()
    );
    let missing_owner = Thread {
        lifecycle_owner_thread_id: Some(id("missing")),
        ..record
    };
    assert!(
        store
            .create_thread(&missing_owner, None, [EventKind::Created], None)
            .is_err()
    );
    assert_eq!(
        store.environment(&environment.id).unwrap(),
        Some(environment)
    );
}

#[test]
fn put_thread_updates_in_place_and_keeps_history() {
    let mut store = store();
    let mut record = thread("thr_1", 1);
    store.put_thread(&record).unwrap();
    store
        .append_events(&record.id, Timestamp(2), [EventKind::Created])
        .unwrap();
    record.status = ThreadStatus::Active;
    record.title = "renamed".into();
    store.put_thread(&record).unwrap();
    assert_eq!(store.thread(&record.id).unwrap(), Some(record.clone()));
    assert_eq!(
        store
            .events(&record.id, SeqRange::ALL, None, Order::Asc, None)
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn pinned_read_and_attention() {
    let store = store();
    store.put_thread(&thread("thr_1", 1)).unwrap();
    store.set_pinned(&id("thr_1"), true).unwrap();
    store.mark_read(&id("thr_1"), Timestamp(5)).unwrap();
    let read = store.thread(&id("thr_1")).unwrap().unwrap();
    assert!(read.pinned);
    assert!(!read.unread());
    store.set_attention(&id("thr_1"), Timestamp(6)).unwrap();
    assert!(store.thread(&id("thr_1")).unwrap().unwrap().unread());
    assert!(matches!(
        store.set_pinned(&id("thr_missing"), true),
        Err(Error::NotFound { what: "thread", .. })
    ));
}

#[test]
fn reopening_a_file_keeps_done() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("kagan.sqlite3");
    let project = store()
        .project(&ProjectId("prj_1".into()))
        .unwrap()
        .unwrap();
    let store = Store::open(&path).unwrap();
    store.put_project(&project).unwrap();
    store.put_thread(&thread("thr_done", 1)).unwrap();
    store.mark_done(&id("thr_done")).unwrap();
    drop(store);

    let store = Store::open(&path).unwrap();
    assert_eq!(
        store.thread(&id("thr_done")).unwrap().unwrap().mark,
        kg_domain::ThreadMark::Done
    );
    drop(store);
}

#[test]
fn set_title_stores_the_title() {
    let store = store();
    store.put_thread(&thread("thr_1", 1)).unwrap();
    let before = store.thread(&id("thr_1")).unwrap().unwrap();
    store.set_title(&id("thr_1"), "Notes").unwrap();
    let after = store.thread(&id("thr_1")).unwrap().unwrap();
    assert_eq!(after.title, "Notes");
    assert!(after.title_locked);
    assert_eq!(after.provider, before.provider);
    assert_eq!(after.environment_id, before.environment_id);
    assert_eq!(after.updated_at, before.updated_at);
    assert!(matches!(
        store.set_title(&id("thr_missing"), "Notes"),
        Err(Error::NotFound { what: "thread", .. })
    ));
}

#[test]
fn claim_conversation_waits_for_this_start_and_refuses_another_threads_id() {
    let mut store = store();
    let mut running = thread("thr_1", 1);
    running.status = ThreadStatus::Active;
    let mut other = thread("thr_2", 2);
    other.status = ThreadStatus::Active;
    store.put_thread(&running).unwrap();
    store.put_thread(&other).unwrap();
    store
        .append_events(&running.id, Timestamp(10), [EventKind::Started])
        .unwrap();
    store
        .append_events(&other.id, Timestamp(11), [EventKind::Started])
        .unwrap();
    let first = Conversation::fresh();
    let second = Conversation::fresh();
    assert!(
        !store
            .claim_conversation(&running.id, &first, None, Timestamp(9))
            .unwrap()
    );
    store
        .set_thread_status(&running.id, ThreadStatus::Idle, Timestamp(12))
        .unwrap();
    assert!(
        !store
            .claim_conversation(&running.id, &first, None, Timestamp(10))
            .unwrap()
    );
    store
        .set_thread_status(&running.id, ThreadStatus::Active, Timestamp(13))
        .unwrap();
    assert!(
        store
            .claim_conversation(&running.id, &first, None, Timestamp(10))
            .unwrap()
    );
    assert_eq!(
        store.conversation(&running.id).unwrap(),
        Some(first.clone())
    );
    assert!(
        !store
            .claim_conversation(&running.id, &second, None, Timestamp(10))
            .unwrap()
    );
    assert!(
        store
            .claim_conversation(&running.id, &second, Some(first), Timestamp(10))
            .unwrap()
    );
    assert_eq!(
        store.conversation(&running.id).unwrap(),
        Some(second.clone())
    );
    assert!(
        !store
            .claim_conversation(&other.id, &second, None, Timestamp(11))
            .unwrap()
    );
    assert_eq!(store.conversation(&other.id).unwrap(), None);
    let third = Conversation::fresh();
    assert!(
        store
            .claim_conversation(&other.id, &third, None, Timestamp(11))
            .unwrap()
    );
    assert_eq!(store.conversation_ids().unwrap().len(), 2);
}

#[test]
fn a_thread_keeps_its_conversation() {
    let store = store();
    store.put_thread(&thread("thr_1", 1)).unwrap();
    assert_eq!(store.conversation(&id("thr_1")).unwrap(), None);
    let conversation = Conversation::fresh();
    store.set_conversation(&id("thr_1"), &conversation).unwrap();
    assert_eq!(
        store.conversation(&id("thr_1")).unwrap(),
        Some(conversation.clone())
    );
    assert!(matches!(
        store.conversation(&id("thr_missing")),
        Err(Error::NotFound { what: "thread", .. })
    ));
    assert!(matches!(
        store.set_conversation(&id("thr_missing"), &conversation),
        Err(Error::NotFound { what: "thread", .. })
    ));
}
#[test]
fn a_locked_title_is_kept() {
    let store = store();
    store.put_thread(&thread("thr_1", 1)).unwrap();
    assert!(store.set_title_once(&id("thr_1"), "Once").unwrap());
    assert!(!store.set_title_once(&id("thr_1"), "Twice").unwrap());
    assert_eq!(store.thread(&id("thr_1")).unwrap().unwrap().title, "Once");
}
#[test]
fn threads_filter_and_page_newest_first() {
    let mut store = store();
    for (name, at) in [("thr_1", 1), ("thr_2", 2), ("thr_3", 3)] {
        store.put_thread(&thread(name, at)).unwrap();
    }
    store.archive_thread(&id("thr_2"), Timestamp(4)).unwrap();
    let ids = |threads: Vec<Thread>| threads.into_iter().map(|t| t.id).collect::<Vec<_>>();
    assert_eq!(
        ids(store.threads(None, None, None, None).unwrap()),
        [id("thr_3"), id("thr_2"), id("thr_1")]
    );
    assert_eq!(
        ids(store.threads(None, Some(false), None, None).unwrap()),
        [id("thr_3"), id("thr_1")]
    );
    assert_eq!(
        ids(store.threads(None, Some(true), None, None).unwrap()),
        [id("thr_2")]
    );
    assert_eq!(
        ids(store
            .threads(None, None, Some(1), Some(Timestamp(3)))
            .unwrap()),
        [id("thr_2")]
    );
    assert!(
        store
            .threads(Some(&ProjectId("prj_2".into())), None, None, None)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn archive_takes_lifecycle_dependents_and_nested_threads_and_unarchive_does_not() {
    let mut store = store();
    store.put_thread(&thread("thr_1", 1)).unwrap();
    store.put_thread(&owned("thr_2", "thr_1", 2)).unwrap();
    store.put_thread(&owned("thr_3", "thr_2", 3)).unwrap();
    store
        .put_thread(&Thread {
            parent_thread_id: Some(id("thr_1")),
            quiet: false,
            ..thread("thr_4", 4)
        })
        .unwrap();
    let archived = store.archive_thread(&id("thr_1"), Timestamp(9)).unwrap();
    assert!(
        archived
            .iter()
            .all(|event| event.kind == EventKind::Archived)
    );
    assert_eq!(
        sorted(archived.into_iter().map(|event| event.thread_id).collect()),
        [id("thr_1"), id("thr_2"), id("thr_3"), id("thr_4")]
    );
    let last = |store: &Store, name| {
        store
            .events(&id(name), SeqRange::ALL, None, Order::Asc, None)
            .unwrap()
            .pop()
            .map(|event| event.kind)
    };
    assert_eq!(last(&store, "thr_3"), Some(EventKind::Archived));
    assert!(
        store
            .archive_thread(&id("thr_1"), Timestamp(10))
            .unwrap()
            .is_empty()
    );
    let archived_at = |name| store.thread(&id(name)).unwrap().unwrap().archived_at;
    assert_eq!(archived_at("thr_3"), Some(Timestamp(9)));
    assert_eq!(archived_at("thr_4"), Some(Timestamp(9)));
    assert_eq!(
        store.unarchive_thread(&id("thr_1"), Timestamp(11)).unwrap()[0].kind,
        EventKind::Unarchived
    );
    assert!(
        store
            .unarchive_thread(&id("thr_1"), Timestamp(12))
            .unwrap()
            .is_empty()
    );
    assert_eq!(last(&store, "thr_1"), Some(EventKind::Unarchived));
    assert_eq!(
        store.thread(&id("thr_1")).unwrap().unwrap().archived_at,
        None
    );
    assert_eq!(
        store.thread(&id("thr_2")).unwrap().unwrap().archived_at,
        Some(Timestamp(9))
    );
    assert!(matches!(
        store.archive_thread(&id("thr_missing"), Timestamp(1)),
        Err(Error::NotFound { .. })
    ));
}

#[test]
fn delete_removes_dependents_and_history() {
    let mut store = store();
    store.put_thread(&thread("thr_1", 1)).unwrap();
    store.put_thread(&owned("thr_2", "thr_1", 2)).unwrap();
    store
        .put_thread(&Thread {
            parent_thread_id: Some(id("thr_1")),
            quiet: false,
            ..thread("thr_3", 3)
        })
        .unwrap();
    store
        .append_events(&id("thr_2"), Timestamp(2), [EventKind::Created])
        .unwrap();
    store
        .conn
        .execute(
            "INSERT INTO pending_interactions (id, thread_id, title, options, created_at) VALUES ('q1', 'thr_2', 'Allow', '[]', 2)",
            [],
        )
        .unwrap();
    assert_eq!(
        sorted(
            store
                .delete_threads(&[id("thr_1")], Timestamp(3), &[])
                .unwrap()
                .into_iter()
                .map(|(event, _)| event.thread_id)
                .collect()
        ),
        [id("thr_1"), id("thr_2")]
    );
    assert_eq!(store.thread(&id("thr_2")).unwrap(), None);
    assert!(
        store
            .events(&id("thr_2"), SeqRange::ALL, None, Order::Asc, None)
            .unwrap()
            .is_empty()
    );
    let pending: i64 = store
        .conn
        .query_row(
            "SELECT COUNT(*) FROM pending_interactions WHERE thread_id = 'thr_2'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(pending, 0);
    assert_eq!(
        store
            .thread(&id("thr_3"))
            .unwrap()
            .unwrap()
            .parent_thread_id,
        None
    );
}
#[test]
fn set_parent_attaches_reparents_and_detaches_with_the_section() {
    let store = store();
    store.put_thread(&thread("thr_a", 1)).unwrap();
    store.put_thread(&thread("thr_b", 2)).unwrap();
    store.put_thread(&thread("thr_child", 3)).unwrap();
    let section = Section {
        id: SectionId("sec_1".into()),
        name: "Reviews".into(),
    };
    store.put_section(&section).unwrap();

    let attached = store
        .set_thread_parent(&id("thr_child"), Some(&id("thr_a")), Some(&section.id))
        .unwrap();
    assert_eq!(attached.parent_thread_id, Some(id("thr_a")));
    assert_eq!(attached.section_id, Some(section.id.clone()));

    let reparented = store
        .set_thread_parent(&id("thr_child"), Some(&id("thr_b")), None)
        .unwrap();
    assert_eq!(reparented.parent_thread_id, Some(id("thr_b")));
    assert_eq!(
        reparented.section_id,
        Some(section.id.clone()),
        "a reparent without a section keeps the section"
    );

    let detached = store
        .set_thread_parent(&id("thr_child"), None, None)
        .unwrap();
    assert_eq!(detached.parent_thread_id, None);
    assert_eq!(detached.section_id, Some(section.id.clone()));

    let other = Section {
        id: SectionId("sec_2".into()),
        name: "Later".into(),
    };
    store.put_section(&other).unwrap();
    let moved = store
        .set_thread_parent(&id("thr_child"), None, Some(&other.id))
        .unwrap();
    assert_eq!(moved.parent_thread_id, None);
    assert_eq!(moved.section_id, Some(other.id));

    assert!(matches!(
        store.set_thread_parent(&id("thr_missing"), Some(&id("thr_a")), None),
        Err(Error::NotFound { .. })
    ));
}

#[test]
fn only_a_settled_turn_or_a_failure_needs_the_person() {
    let store = store();
    store.put_thread(&thread("thr_1", 0)).unwrap();
    let thread_id = id("thr_1");
    store.mark_read(&thread_id, Timestamp(1)).unwrap();
    let unread = |store: &Store| store.thread(&thread_id).unwrap().unwrap().unread();
    for (status, at) in [
        (ThreadStatus::Starting, 2),
        (ThreadStatus::Idle, 3),
        (ThreadStatus::Active, 4),
        (ThreadStatus::Stopping, 5),
        (ThreadStatus::Idle, 6),
    ] {
        store
            .set_thread_status(&thread_id, status, Timestamp(at))
            .unwrap();
    }
    assert!(!unread(&store), "starting, stopping and stop are quiet");
    store
        .set_thread_status(&thread_id, ThreadStatus::Active, Timestamp(7))
        .unwrap();
    store
        .set_thread_status(&thread_id, ThreadStatus::Idle, Timestamp(8))
        .unwrap();
    assert!(
        !unread(&store),
        "a turn that ends without attention is quiet"
    );
    store.set_attention(&thread_id, Timestamp(10)).unwrap();
    assert!(unread(&store));
    store.mark_read(&thread_id, Timestamp(11)).unwrap();
    store
        .set_thread_status(&thread_id, ThreadStatus::Starting, Timestamp(12))
        .unwrap();
    store
        .set_thread_status(&thread_id, ThreadStatus::Error, Timestamp(13))
        .unwrap();
    assert!(unread(&store), "a failed start needs the person");
}

#[test]
fn plugin_thread_metadata_is_separate_and_deleted_with_its_thread() {
    let mut store = store();
    let thread = thread("thr_1", 0);
    let one = PluginId("one".into());
    let two = PluginId("two".into());
    store.put_thread(&thread).unwrap();
    store
        .set_thread_metadata(&thread.id, &one, &json!({"role":"master"}))
        .unwrap();
    store
        .set_thread_metadata(&thread.id, &two, &json!({"role":"child"}))
        .unwrap();
    assert_eq!(
        store.thread_metadata(&thread.id, &one).unwrap(),
        Some(json!({"role":"master"}))
    );
    assert_eq!(
        store.thread_metadata(&thread.id, &two).unwrap(),
        Some(json!({"role":"child"}))
    );
    store
        .delete_threads(std::slice::from_ref(&thread.id), Timestamp(1), &[])
        .unwrap();
    assert_eq!(store.thread_metadata(&thread.id, &one).unwrap(), None);
}

#[test]
fn owned_threads_reaches_every_lifecycle_descendant() {
    let store = store();
    store.put_thread(&thread("thr_parent", 1)).unwrap();
    store
        .put_thread(&owned("thr_child", "thr_parent", 2))
        .unwrap();
    store
        .put_thread(&owned("thr_grandchild", "thr_child", 3))
        .unwrap();
    store.put_thread(&thread("thr_other", 4)).unwrap();

    assert_eq!(
        sorted(store.owned_threads(&id("thr_parent")).unwrap()),
        sorted(vec![
            id("thr_parent"),
            id("thr_child"),
            id("thr_grandchild"),
        ])
    );
}

#[test]
fn a_thread_keeps_its_own_notification_level() {
    let store = store();
    let record = thread("thr_1", 7);
    store.put_thread(&record).unwrap();
    assert_eq!(
        store.thread(&record.id).unwrap().unwrap().notify,
        kg_domain::ThreadNotify::Default
    );
    store
        .set_notify(&record.id, kg_domain::ThreadNotify::Muted)
        .unwrap();
    assert_eq!(
        store.thread(&record.id).unwrap().unwrap().notify,
        kg_domain::ThreadNotify::Muted
    );
    assert!(
        store
            .set_notify(&id("thr_missing"), kg_domain::ThreadNotify::All)
            .is_err()
    );
}

#[test]
fn a_thread_keeps_the_link_it_was_put_with() {
    let store = store();
    let mut record = thread("thr_1", 1);
    record.link = kg_domain::Link::Acp;
    store.put_thread(&record).unwrap();
    assert_eq!(
        store.thread(&id("thr_1")).unwrap().unwrap().link,
        kg_domain::Link::Acp
    );
    record.link = kg_domain::Link::Terminal;
    store.put_thread(&record).unwrap();
    assert_eq!(
        store.thread(&id("thr_1")).unwrap().unwrap().link,
        kg_domain::Link::Terminal
    );
}

#[test]
fn fork_points_read_only_for_the_current_conversation() {
    let store = store();
    store.put_thread(&thread("thr_1", 1)).unwrap();
    store.set_forks(&id("thr_1"), true).unwrap();
    let first = Conversation::fresh();
    let second = Conversation::fresh();
    store.set_conversation(&id("thr_1"), &first).unwrap();
    store
        .put_fork_point(&id("thr_1"), 2, &first, &"c_1".parse().unwrap())
        .unwrap();
    assert_eq!(
        store.fork_cursor(&id("thr_1"), 2).unwrap(),
        Some("c_1".parse::<Cursor>().unwrap())
    );
    store
        .put_fork_point(&id("thr_1"), 2, &first, &"c_9".parse().unwrap())
        .unwrap();
    assert_eq!(
        store.fork_cursor(&id("thr_1"), 2).unwrap(),
        Some("c_9".parse::<Cursor>().unwrap()),
        "a repeated point replaces the cursor it named"
    );
    store.set_conversation(&id("thr_1"), &second).unwrap();
    assert_eq!(
        store.fork_cursor(&id("thr_1"), 2).unwrap(),
        None,
        "a point another conversation announced never reads"
    );
    store
        .put_fork_point(&id("thr_1"), 2, &second, &"c_2".parse().unwrap())
        .unwrap();
    assert_eq!(
        store.fork_cursor(&id("thr_1"), 2).unwrap(),
        Some("c_2".parse::<Cursor>().unwrap())
    );
    store.drop_fork_point(&id("thr_1"), 2).unwrap();
    assert_eq!(store.fork_cursor(&id("thr_1"), 2).unwrap(), None);
}

#[test]
fn claiming_a_conversation_clears_fork_from_and_drops_old_points() {
    let mut store = store();
    let environment = ready_environment(&store);
    let mut source = thread("thr_src", 1);
    source.status = ThreadStatus::Active;
    store.put_thread(&source).unwrap();
    let source_conversation = Conversation::fresh();
    store
        .set_conversation(&source.id, &source_conversation)
        .unwrap();
    store
        .append_events(&source.id, Timestamp(10), [EventKind::Started])
        .unwrap();
    let fork = ForkSource {
        thread: source.id.clone(),
        conversation: source_conversation.clone(),
        cursor: None,
    };
    let mut dest = thread("thr_new", 2);
    dest.environment_id = Some(environment.id.clone());
    dest.status = ThreadStatus::Starting;
    store
        .create_thread(
            &dest,
            None,
            [EventKind::Notice {
                severity: kg_domain::NoticeSeverity::Info,
                text: "Continued".into(),
            }],
            Some(&Seed {
                from: source.id.clone(),
                before: None,
                fork: fork.clone(),
            }),
        )
        .unwrap();
    assert_eq!(store.fork_from(&dest.id).unwrap(), Some(fork));
    store
        .put_fork_point(&dest.id, 2, &source_conversation, &"c_1".parse().unwrap())
        .unwrap();
    store
        .append_events(&dest.id, Timestamp(11), [EventKind::Started])
        .unwrap();
    let next = Conversation::fresh();
    assert!(
        store
            .claim_conversation(&dest.id, &next, None, Timestamp(11))
            .unwrap()
    );
    assert_eq!(store.fork_from(&dest.id).unwrap(), None);
    assert_eq!(
        store.fork_cursor(&dest.id, 2).unwrap(),
        None,
        "the old conversation's points go with the fork"
    );
    assert!(matches!(
        store.fork_from(&id("thr_missing")),
        Err(Error::NotFound { .. })
    ));
}

fn copied_source(store: &mut Store) -> ThreadId {
    let source = thread("thr_src", 1);
    store.put_thread(&source).unwrap();
    let user = |text: &str| EventKind::Message {
        role: kg_domain::Role::User,
        text: text.into(),
        message_id: None,
        attachments: Vec::new(),
    };
    let agent = |text: &str| EventKind::Message {
        role: kg_domain::Role::Agent,
        text: text.into(),
        message_id: None,
        attachments: Vec::new(),
    };
    store
        .append_events(&source.id, Timestamp(10), [EventKind::Created, user("one")])
        .unwrap();
    store
        .append_events(&source.id, Timestamp(11), [agent("reply")])
        .unwrap();
    store
        .append_events(
            &source.id,
            Timestamp(12),
            [
                EventKind::TurnStarted,
                EventKind::Usage { used: 1, size: 2 },
            ],
        )
        .unwrap();
    store
        .append_events(&source.id, Timestamp(13), [user("two")])
        .unwrap();
    store
        .append_events(
            &source.id,
            Timestamp(14),
            [EventKind::Rewound { before_seq: 6 }],
        )
        .unwrap();
    store
        .append_events(
            &source.id,
            Timestamp(15),
            [
                user("three"),
                EventKind::TurnEnded {
                    outcome: kg_domain::TurnOutcome::Completed,
                    error: None,
                },
            ],
        )
        .unwrap();
    source.id
}

fn continued(store: &mut Store, name: &str, at: i64, seed: &Seed) -> ThreadId {
    let environment = store
        .environment(&kg_domain::EnvironmentId("env_1".into()))
        .unwrap()
        .unwrap();
    let mut dest = thread(name, at);
    dest.environment_id = Some(environment.id.clone());
    store
        .create_thread(
            &dest,
            None,
            [EventKind::Notice {
                severity: kg_domain::NoticeSeverity::Info,
                text: "Continued".into(),
            }],
            Some(seed),
        )
        .unwrap();
    dest.id
}

#[test]
fn copy_conversation_keeps_times_order_and_only_visible_conversation_rows() {
    let mut store = store();
    ready_environment(&store);
    let from = copied_source(&mut store);
    let conversation = Conversation::fresh();
    let dest = continued(
        &mut store,
        "thr_whole",
        20,
        &Seed {
            from,
            before: None,
            fork: ForkSource {
                thread: id("thr_src"),
                conversation,
                cursor: None,
            },
        },
    );
    let events = store
        .events(&dest, SeqRange::ALL, None, Order::Asc, None)
        .unwrap();
    assert_eq!(
        events
            .iter()
            .map(|event| (event.seq, event.at, event.kind.type_name()))
            .collect::<Vec<_>>(),
        [
            (1, Timestamp(20), "created"),
            (2, Timestamp(10), "message"),
            (3, Timestamp(11), "message"),
            (4, Timestamp(12), "turn.started"),
            (5, Timestamp(15), "message"),
            (6, Timestamp(15), "turn.ended"),
            (7, Timestamp(20), "notice"),
        ],
        "the copy keeps each row's time and order, and leaves the lifecycle, usage and rewound rows"
    );
    assert_eq!(
        events
            .iter()
            .filter(|event| event.kind.type_name() == "message")
            .map(|event| match &event.kind {
                EventKind::Message { text, .. } => text.clone(),
                _ => unreachable!(),
            })
            .collect::<Vec<_>>(),
        ["one", "reply", "three"]
    );
}

#[test]
fn copy_conversation_before_a_seq_copies_only_the_rows_before_it() {
    let mut store = store();
    ready_environment(&store);
    let from = copied_source(&mut store);
    let conversation = Conversation::fresh();
    let dest = continued(
        &mut store,
        "thr_part",
        21,
        &Seed {
            from,
            before: Some(6),
            fork: ForkSource {
                thread: id("thr_src"),
                conversation,
                cursor: None,
            },
        },
    );
    let events = store
        .events(&dest, SeqRange::ALL, None, Order::Asc, None)
        .unwrap();
    assert_eq!(
        events
            .iter()
            .map(|event| event.kind.type_name())
            .collect::<Vec<_>>(),
        ["created", "message", "message", "turn.started", "notice"],
        "a bound copies only the rows before it"
    );
}

#[test]
fn a_seeded_thread_lists_the_copy_before_its_notice() {
    let mut store = store();
    let environment = ready_environment(&store);
    let source = thread("thr_src", 1);
    store.put_thread(&source).unwrap();
    let conversation = Conversation::fresh();
    store
        .append_events(
            &source.id,
            Timestamp(3),
            [
                EventKind::Created,
                EventKind::Message {
                    role: kg_domain::Role::User,
                    text: "hi".into(),
                    message_id: None,
                    attachments: Vec::new(),
                },
                EventKind::Message {
                    role: kg_domain::Role::Agent,
                    text: "hello".into(),
                    message_id: None,
                    attachments: Vec::new(),
                },
            ],
        )
        .unwrap();
    let fork = ForkSource {
        thread: source.id.clone(),
        conversation: conversation.clone(),
        cursor: None,
    };
    let mut dest = thread("thr_new", 4);
    dest.environment_id = Some(environment.id.clone());
    store
        .create_thread(
            &dest,
            None,
            [EventKind::Notice {
                severity: kg_domain::NoticeSeverity::Info,
                text: "Continued from \"t\".".into(),
            }],
            Some(&Seed {
                from: source.id.clone(),
                before: None,
                fork: fork.clone(),
            }),
        )
        .unwrap();
    assert_eq!(store.fork_from(&dest.id).unwrap(), Some(fork));
    let events = store
        .events(&dest.id, SeqRange::ALL, None, Order::Asc, None)
        .unwrap();
    assert_eq!(
        events
            .iter()
            .map(|event| event.kind.type_name())
            .collect::<Vec<_>>(),
        ["created", "message", "message", "notice"]
    );
    assert!(
        events[3].seq > events[2].seq,
        "the run's notice reads after the copied history"
    );
}

#[test]
fn forks_all_is_none_when_the_agent_does_not_fork() {
    let store = store();
    store.put_thread(&thread("thr_1", 1)).unwrap();
    store.put_thread(&thread("thr_2", 2)).unwrap();
    let conversation = Conversation::fresh();
    store.set_conversation(&id("thr_1"), &conversation).unwrap();
    store.set_conversation(&id("thr_2"), &conversation).unwrap();
    store.set_forks(&id("thr_1"), true).unwrap();
    store
        .put_fork_point(&id("thr_1"), 2, &conversation, &"c_1".parse().unwrap())
        .unwrap();
    store
        .put_fork_point(&id("thr_1"), 4, &conversation, &"c_2".parse().unwrap())
        .unwrap();
    store
        .put_fork_point(&id("thr_2"), 2, &conversation, &"c_1".parse().unwrap())
        .unwrap();
    let mut before = std::collections::BTreeSet::new();
    before.insert(2u64);
    before.insert(4u64);
    assert_eq!(
        store.forks_all().unwrap(),
        [
            (id("thr_1"), Forks::Session { before }),
            (id("thr_2"), Forks::None),
        ]
        .into_iter()
        .collect()
    );
    assert!(matches!(
        store.set_forks(&id("thr_missing"), true),
        Err(Error::NotFound { .. })
    ));
}

#[test]
fn fork_cursor_needs_an_advertised_fork() {
    let store = store();
    store.put_thread(&thread("thr_1", 1)).unwrap();
    let conversation = Conversation::fresh();
    store.set_conversation(&id("thr_1"), &conversation).unwrap();
    store
        .put_fork_point(&id("thr_1"), 2, &conversation, &"c_1".parse().unwrap())
        .unwrap();
    assert_eq!(
        store.fork_cursor(&id("thr_1"), 2).unwrap(),
        None,
        "a point reads only while the agent advertises fork"
    );
    store.set_forks(&id("thr_1"), true).unwrap();
    assert_eq!(
        store.fork_cursor(&id("thr_1"), 2).unwrap(),
        Some("c_1".parse::<Cursor>().unwrap())
    );
    store.set_forks(&id("thr_1"), false).unwrap();
    assert_eq!(store.fork_cursor(&id("thr_1"), 2).unwrap(), None);
}

#[test]
fn replace_fork_points_replaces_clears_and_leaves_others() {
    let mut store = store();
    store.put_thread(&thread("thr_1", 1)).unwrap();
    store.put_thread(&thread("thr_2", 1)).unwrap();
    let one = Conversation::fresh();
    let two = Conversation::fresh();
    store.set_conversation(&id("thr_1"), &one).unwrap();
    store.set_conversation(&id("thr_2"), &two).unwrap();
    store.set_forks(&id("thr_1"), true).unwrap();
    store.set_forks(&id("thr_2"), true).unwrap();
    store
        .put_fork_point(&id("thr_1"), 2, &one, &"c_1".parse().unwrap())
        .unwrap();
    store
        .put_fork_point(&id("thr_2"), 2, &two, &"c_9".parse().unwrap())
        .unwrap();
    store
        .replace_fork_points(&id("thr_1"), &one, &[(4, "c_2".parse::<Cursor>().unwrap())])
        .unwrap();
    assert_eq!(store.fork_cursor(&id("thr_1"), 2).unwrap(), None);
    assert_eq!(
        store.fork_cursor(&id("thr_1"), 4).unwrap(),
        Some("c_2".parse::<Cursor>().unwrap())
    );
    assert_eq!(
        store.fork_cursor(&id("thr_2"), 2).unwrap(),
        Some("c_9".parse::<Cursor>().unwrap()),
        "the other thread's points stay"
    );
    store.replace_fork_points(&id("thr_1"), &one, &[]).unwrap();
    assert_eq!(store.fork_cursor(&id("thr_1"), 4).unwrap(), None);
    assert_eq!(
        store.fork_cursor(&id("thr_2"), 2).unwrap(),
        Some("c_9".parse::<Cursor>().unwrap())
    );
}
