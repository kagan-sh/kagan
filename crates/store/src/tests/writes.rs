use std::{
    sync::mpsc,
    thread as std_thread,
    time::{Duration, Instant},
};

use kg_domain::{EventKind, Timestamp};

use super::{id, thread};
use crate::Store;
use crate::store::ScreenRow;

#[test]
fn write_transactions_wait_for_a_concurrent_writer_under_wal() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("kagan.sqlite3");
    let mut store = Store::open(&path).unwrap();
    store
        .put_project(&kg_domain::Project {
            id: kg_domain::ProjectId("prj_1".into()),
            kind: kg_domain::ProjectKind::Standard,
            name: "kagan".into(),
            path: "/code/kagan".into(),
            git_remote_url: None,
            sort: 0,
            program: None,
        })
        .unwrap();
    let record = thread("thr_wal", 1);
    store.put_thread(&record).unwrap();
    store
        .append_events(&record.id, Timestamp(1), [EventKind::Started])
        .unwrap();

    let (ready_tx, ready_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let held_path = path.clone();
    let holder = std_thread::spawn(move || {
        let conn = rusqlite::Connection::open(held_path).unwrap();
        conn.pragma_update(None, "busy_timeout", 5000).unwrap();
        conn.execute_batch("BEGIN IMMEDIATE").unwrap();
        ready_tx.send(()).unwrap();
        release_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        conn.execute_batch("COMMIT").unwrap();
    });
    ready_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    let releaser = std_thread::spawn(move || {
        std_thread::sleep(Duration::from_millis(120));
        release_tx.send(()).unwrap();
    });

    let row = ScreenRow {
        thread_id: record.id.clone(),
        started_seq: 1,
        cols: 80,
        rows: 24,
        replay: b"abc".to_vec(),
        history_dropped: 0,
        screen_kept: true,
    };
    let started = Instant::now();
    let written = store.put_screen(&row);
    let elapsed = started.elapsed();
    assert!(
        written.is_ok(),
        "the write did not wait for the concurrent writer: {written:?}"
    );
    assert!(
        elapsed >= Duration::from_millis(100),
        "the write did not wait for the concurrent writer: {elapsed:?}"
    );
    holder.join().unwrap();
    releaser.join().unwrap();
    assert_eq!(
        store.screen_replay(&id("thr_wal")).unwrap(),
        Some(b"abc".to_vec())
    );
}
