use kg_domain::{
    Attachment, MessageOrigin, PluginId, Project, ProjectId, ProjectKind, QueuedMessage,
};

use super::{id, store, thread};
use crate::Store;

fn row(id: u64, text: &str) -> QueuedMessage {
    QueuedMessage {
        id,
        text: text.into(),
        attachments: Vec::new(),
        origin: None,
    }
}

#[test]
fn a_thread_keeps_its_waiting_messages_in_the_order_they_send() {
    let mut store = store();
    store.put_thread(&thread("thr_queue", 1)).unwrap();
    store
        .save_queued(
            &id("thr_queue"),
            &[row(1, "first"), row(2, "second"), row(3, "third")],
        )
        .unwrap();

    let all = store.queued_messages().unwrap();
    assert_eq!(all.len(), 3);
    assert!(all.iter().all(|(thread, _)| *thread == id("thr_queue")));
    assert_eq!(
        all.into_iter().map(|(_, row)| row).collect::<Vec<_>>(),
        [row(1, "first"), row(2, "second"), row(3, "third")],
        "a row keeps its number, its text and its place"
    );
}

#[test]
fn threads_keep_their_own_rows_and_a_save_replaces_them() {
    let mut store = store();
    store.put_thread(&thread("thr_one", 1)).unwrap();
    store.put_thread(&thread("thr_two", 2)).unwrap();
    store
        .save_queued(&id("thr_one"), &[row(1, "one"), row(2, "two")])
        .unwrap();
    store
        .save_queued(&id("thr_two"), &[row(1, "other")])
        .unwrap();

    store
        .save_queued(&id("thr_one"), &[row(2, "two, edited")])
        .unwrap();

    let all = store.queued_messages().unwrap();
    assert_eq!(
        all,
        [
            (id("thr_one"), row(2, "two, edited")),
            (id("thr_two"), row(1, "other")),
        ]
    );
}

#[test]
fn a_waiting_message_keeps_its_files_and_origin_across_a_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("kagan.db");
    let file = Attachment::File {
        name: "note.txt".into(),
        uri: "/tmp/note.txt".into(),
        mime_type: Some("text/plain".into()),
        size: 6,
    };
    let row = QueuedMessage {
        id: 4,
        text: "look".into(),
        attachments: vec![file.clone()],
        origin: Some(MessageOrigin::Plugin {
            plugin_id: PluginId("dev.test".into()),
            user_gesture: false,
        }),
    };
    {
        let mut store = Store::open(&path).unwrap();
        store
            .put_project(&Project {
                id: ProjectId("prj_1".into()),
                kind: ProjectKind::Standard,
                name: "kagan".into(),
                path: "/code/kagan".into(),
                git_remote_url: None,
                sort: 0,
                program: None,
            })
            .unwrap();
        store.put_thread(&thread("thr_files", 1)).unwrap();
        store
            .save_queued(&id("thr_files"), std::slice::from_ref(&row))
            .unwrap();
    }
    let store = Store::open(&path).unwrap();
    assert_eq!(store.queued_messages().unwrap(), [(id("thr_files"), row)]);
}

#[test]
fn deleting_a_thread_takes_its_waiting_messages() {
    let mut store = store();
    store.put_thread(&thread("thr_gone", 1)).unwrap();
    store
        .save_queued(&id("thr_gone"), &[row(1, "never sent")])
        .unwrap();
    store.conn.execute("DELETE FROM threads", []).unwrap();
    assert!(store.queued_messages().unwrap().is_empty());
}
