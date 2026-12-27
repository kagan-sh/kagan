use std::collections::BTreeMap;
use std::io::{BufReader, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use gpui::{Task, TestAppContext};
use kg_core::{Approval, CoreEventItem};
use kg_domain::{
    Event, EventKind, ExtraTerminal, Forks, Link, Op, OpError, OpResult, PendingInteraction,
    PendingInteractionId, PreferenceOp, ProjectId, SavedProgram, Section, SectionId, Thread,
    ThreadId, ThreadIndicator, ThreadMark, ThreadNotify, ThreadOp, ThreadRuntime, ThreadStatus,
    Timestamp, Visibility, prefs,
};
use kg_protocol::{
    AnswerTarget, ClientFrame, ClientHello, ClientRole, CompactGrid, CompactRow, FrameResult,
    GridRowDiff, GridSnapshot, GridUpdate, HostEvent, HostFrame, HostId, MAX_FRAME_BYTES,
    NoiseStream, NotificationEvent, PROTOCOL_VERSION, PreferenceDelta, ServerHello, SigningKeypair,
    StyledSpan, Topic, VerifyingPubkey, WorkspaceDelta, decode_line, encode_line, read_frame_line,
};
use serde_json::{Value, json};

use super::HostClient;
use super::remote::types::TopicSet;
use super::remote::{ConnectionState, RemoteConfig, RemoteHostClient, RemoteTarget};
use super::support_test::handshake;
use super::support_test::{loopback, read_frame, spawn_server, write_frame};

type OpTask = Task<Result<OpResult, OpError>>;

fn setup(cx: &mut TestAppContext) -> tempfile::TempDir {
    cx.executor().allow_parking();
    crate::tests::kagan::theme_only(cx)
}

fn sample_thread(id: &str, project_id: &str) -> Thread {
    Thread {
        id: ThreadId(id.into()),
        project_id: ProjectId(project_id.into()),
        environment_id: None,
        title: "Sample".into(),
        title_locked: false,
        provider: "sh".into(),
        link: Link::Terminal,
        status: ThreadStatus::Idle,
        visibility: Visibility::Visible,
        parent_thread_id: None,
        quiet: false,
        notify: ThreadNotify::Default,
        lifecycle_owner_thread_id: None,
        section_id: None,
        pinned: false,
        last_read_at: None,
        latest_attention_at: Timestamp(0),
        mark: ThreadMark::None,
        archived_at: None,
        created_at: Timestamp(0),
        updated_at: Timestamp(0),
    }
}

fn reply_done(writer: &mut impl Write, id: u64) {
    write_frame(
        writer,
        &HostFrame::Reply {
            id,
            result: FrameResult::Ok(Box::new(OpResult::Done)),
        },
    );
}

fn snapshot(generation: u64, threads: Vec<Thread>, pending: Vec<PendingInteraction>) -> HostFrame {
    HostFrame::Snapshot {
        generation,
        projects: Vec::new(),
        threads,
        environments: Vec::new(),
        pending,
    }
}

fn two_dispatches(cx: &mut TestAppContext) -> (OpTask, OpTask) {
    let first = cx.update(|cx| {
        HostClient::global(cx).dispatch(
            Op::Preference(PreferenceOp::Get {
                key: prefs::CONFIRM_ARCHIVE.into(),
            }),
            cx,
        )
    });
    let second = cx.update(|cx| {
        HostClient::global(cx).dispatch(
            Op::Preference(PreferenceOp::Get {
                key: prefs::NOTIFY.into(),
            }),
            cx,
        )
    });
    (first, second)
}

#[gpui::test]
async fn remote_client_handshakes_and_caches_initial_snapshot(cx: &mut TestAppContext) {
    let _data = setup(cx);
    let (go_tx, go_rx) = mpsc::channel::<()>();
    let (addr, server) = spawn_server(Some("secret"), move |mut stream, _reader| {
        go_rx.recv().unwrap();
        write_frame(
            &mut stream,
            &HostFrame::Snapshot {
                generation: 7,
                projects: Vec::new(),
                threads: vec![sample_thread("thr_one", "prj_one")],
                environments: Vec::new(),
                pending: Vec::new(),
            },
        );
    });
    cx.update(|cx| HostClient::connect_remote(loopback(addr, Some("secret")), cx).unwrap());
    let mut events = cx.update(|cx| HostClient::global(cx).subscribe_events(cx));
    go_tx.send(()).unwrap();
    crate::tests::kagan::wait_until(cx, |cx| {
        cx.update(|cx| HostClient::global(cx).snapshot(cx).generation == 7)
    });
    let CoreEventItem::Event(initial) = events.recv().await else {
        panic!("expected a snapshot workspace change");
    };
    assert!(matches!(
        initial.as_ref(),
        kg_core::CoreEvent::WorkspaceChanged { generation: 7 }
    ));
    cx.update(|cx| {
        let client = HostClient::global(cx);
        assert!(client.workspace().is_none());
        let first = client.snapshot(cx);
        let second = client.snapshot(cx);
        assert!(Arc::ptr_eq(&first, &second));
        assert_eq!(first.threads.len(), 1);
        assert_eq!(first.threads[0].id, ThreadId("thr_one".into()));
        let id = ThreadId("thr_one".into());
        let thread = client.thread(&id, cx).expect("thread from snapshot");
        assert_eq!(thread.id, id);
        assert!(client.project(&thread.project_id, cx).is_none());
        assert!(
            client
                .environment(&kg_domain::EnvironmentId("env_missing".into()), cx)
                .is_none()
        );
        assert_eq!(
            client.thread_indicator(&thread, cx),
            ThreadIndicator::Unread
        );
    });
    server.join().unwrap();
}

#[gpui::test]
fn remote_client_thread_indicators_follow_sidebar_precedence(cx: &mut TestAppContext) {
    let _data = setup(cx);
    let mut threads = Vec::new();
    let mut thread = sample_thread("thr_asked", "prj");
    thread.status = ThreadStatus::Error;
    threads.push(thread);
    let mut thread = sample_thread("thr_failed", "prj");
    thread.status = ThreadStatus::Error;
    threads.push(thread);
    let mut thread = sample_thread("thr_stopping", "prj");
    thread.status = ThreadStatus::Stopping;
    threads.push(thread);
    let mut thread = sample_thread("thr_active", "prj");
    thread.status = ThreadStatus::Active;
    threads.push(thread);
    let mut thread = sample_thread("thr_starting", "prj");
    thread.status = ThreadStatus::Starting;
    threads.push(thread);
    let mut thread = sample_thread("thr_unread", "prj");
    thread.latest_attention_at = Timestamp(1);
    threads.push(thread);
    let mut thread = sample_thread("thr_idle", "prj");
    thread.last_read_at = Some(Timestamp(0));
    thread.latest_attention_at = Timestamp(0);
    threads.push(thread);
    let pending = vec![PendingInteraction {
        id: PendingInteractionId("int_asked".into()),
        thread_id: ThreadId("thr_asked".into()),
        title: "Allow?".into(),
        options: Vec::new(),
        fields: None,
        detail: None,
        other: false,
        created_at: Timestamp(0),
    }];
    let (addr, server) = spawn_server(None, move |mut stream, _reader| {
        write_frame(&mut stream, &snapshot(1, threads, pending));
    });
    let remote = RemoteHostClient::connect(loopback(addr, None)).unwrap();
    cx.update(|cx| HostClient::install_remote(remote.clone(), cx));
    crate::tests::kagan::wait_until(cx, |cx| {
        cx.update(|cx| HostClient::global(cx).snapshot(cx).generation == 1)
    });
    let expected = [
        ("thr_asked", ThreadIndicator::Needs),
        ("thr_failed", ThreadIndicator::Failed),
        ("thr_stopping", ThreadIndicator::Working),
        ("thr_active", ThreadIndicator::Working),
        ("thr_starting", ThreadIndicator::Working),
        ("thr_unread", ThreadIndicator::Unread),
        ("thr_idle", ThreadIndicator::Idle),
    ];
    cx.update(|cx| {
        let client = HostClient::global(cx);
        let indicators = client.thread_indicators(cx);
        let remote_indicators = remote.thread_indicators();
        for (name, want) in expected {
            let id = ThreadId(name.into());
            let thread = client.thread(&id, cx).expect("thread in snapshot");
            assert_eq!(client.thread_indicator(&thread, cx), want, "{name}");
            assert_eq!(remote.thread_indicator(&thread), want, "{name}");
            assert_eq!(indicators.get(&id), Some(&want), "{name}");
            assert_eq!(remote_indicators.get(&id), Some(&want), "{name}");
        }
    });
    server.join().unwrap();
}

#[gpui::test]
fn remote_client_reads_snapshot_seams(cx: &mut TestAppContext) {
    let _data = setup(cx);
    let pending = |thread: &str| PendingInteraction {
        id: PendingInteractionId(format!("int_{thread}")),
        thread_id: ThreadId(thread.into()),
        title: "Allow?".into(),
        options: Vec::new(),
        fields: None,
        detail: None,
        other: false,
        created_at: Timestamp(0),
    };
    let mut needs = sample_thread("thr_needs", "prj");
    needs.status = ThreadStatus::Idle;
    let mut archived = sample_thread("thr_archived", "prj");
    archived.status = ThreadStatus::Active;
    archived.archived_at = Some(Timestamp(1));
    let mut hidden = sample_thread("thr_hidden", "prj");
    hidden.status = ThreadStatus::Starting;
    hidden.visibility = Visibility::Hidden;
    let mut stopping = sample_thread("thr_stopping", "prj");
    stopping.status = ThreadStatus::Stopping;
    let mut idle = sample_thread("thr_idle", "prj");
    idle.last_read_at = Some(Timestamp(0));
    idle.latest_attention_at = Timestamp(0);
    let threads = vec![needs, archived, hidden, stopping, idle];
    let pending = vec![
        pending("thr_needs"),
        pending("thr_archived"),
        pending("thr_hidden"),
    ];
    let (addr, server) = spawn_server(None, move |mut stream, _reader| {
        write_frame(&mut stream, &snapshot(1, threads, pending));
    });
    cx.update(|cx| HostClient::connect_remote(loopback(addr, None), cx).unwrap());
    crate::tests::kagan::wait_until(cx, |cx| {
        cx.update(|cx| HostClient::global(cx).snapshot(cx).generation == 1)
    });
    let records = cx.update(|cx| HostClient::global(cx).thread_records(cx));
    assert_eq!(records.len(), 5);
    for id in [
        "thr_needs",
        "thr_archived",
        "thr_hidden",
        "thr_stopping",
        "thr_idle",
    ] {
        let id = ThreadId(id.into());
        assert!(records.iter().any(|thread| thread.id == id), "{id}");
    }
    let asked = cx.update(|cx| HostClient::global(cx).active_pending_interactions(cx));
    let asked = cx
        .foreground_executor()
        .block_test(asked)
        .expect("pending interactions");
    assert_eq!(asked.len(), 3);
    for thread in ["thr_needs", "thr_archived", "thr_hidden"] {
        let id = ThreadId(thread.into());
        assert!(asked.iter().any(|pending| pending.thread_id == id), "{id}");
    }
    cx.update(|cx| {
        let client = HostClient::global(cx);
        assert_eq!(client.needs_count(cx), 1);
        assert_eq!(client.busy_threads(cx), 2);
        assert_eq!(client.running_programs(cx), 3);
    });
    server.join().unwrap();
}

#[gpui::test]
fn remote_client_multiplexes_dispatch_replies_out_of_order(cx: &mut TestAppContext) {
    let _data = setup(cx);
    let (addr, server) = spawn_server(None, |mut stream, mut reader| {
        let first: ClientFrame = read_frame(&mut reader);
        let second: ClientFrame = read_frame(&mut reader);
        let (first_id, second_id) = match (first, second) {
            (ClientFrame::Dispatch { id: first, .. }, ClientFrame::Dispatch { id: second, .. }) => {
                (first, second)
            }
            other => panic!("expected dispatches, got {other:?}"),
        };
        assert_ne!(first_id, second_id);
        write_frame(
            &mut stream,
            &HostFrame::Reply {
                id: second_id,
                result: FrameResult::Ok(Box::new(OpResult::Text("second".into()))),
            },
        );
        write_frame(
            &mut stream,
            &HostFrame::Reply {
                id: first_id,
                result: FrameResult::Err(OpError::Invalid("first failed".into())),
            },
        );
    });
    cx.update(|cx| HostClient::connect_remote(loopback(addr, None), cx).unwrap());
    let (first, second) = two_dispatches(cx);
    let second = cx.foreground_executor().block_test(second).unwrap();
    assert_eq!(second, OpResult::Text("second".into()));
    let first = cx.foreground_executor().block_test(first).unwrap_err();
    assert_eq!(first, OpError::Invalid("first failed".into()));
    server.join().unwrap();
}

#[gpui::test]
fn remote_client_sends_thread_and_standalone_answers(cx: &mut TestAppContext) {
    let _data = setup(cx);
    let thread_id = ThreadId("thr_question".into());
    let server_thread = thread_id.clone();
    let (addr, server) = spawn_server(None, move |mut stream, mut reader| {
        let frame: ClientFrame = read_frame(&mut reader);
        let ClientFrame::PersonAnswer {
            id,
            target,
            option_id,
            fields,
            ..
        } = frame
        else {
            panic!("expected a person answer");
        };
        assert_eq!(
            target,
            AnswerTarget::Thread {
                thread_id: server_thread,
                interaction_id: PendingInteractionId("int_thread".into()),
            }
        );
        assert_eq!(option_id, "approve");
        assert_eq!(fields.get("name").and_then(Value::as_str), Some("Ada"));
        reply_done(&mut stream, id);
        let frame: ClientFrame = read_frame(&mut reader);
        let ClientFrame::PersonAnswer {
            id,
            target,
            option_id,
            fields,
            ..
        } = frame
        else {
            panic!("expected a standalone answer");
        };
        assert_eq!(
            target,
            AnswerTarget::Standalone {
                interaction_id: PendingInteractionId("int_standalone".into()),
            }
        );
        assert_eq!(option_id, "approve");
        assert!(fields.is_empty());
        reply_done(&mut stream, id);
    });
    cx.update(|cx| HostClient::connect_remote(loopback(addr, None), cx).unwrap());
    let fields = BTreeMap::from([("name".to_owned(), json!("Ada"))]);
    let answered_thread = cx.update(|cx| {
        HostClient::global(cx).answer(
            &thread_id,
            PendingInteractionId("int_thread".into()),
            "approve".into(),
            fields,
            cx,
        )
    });
    assert!(matches!(
        cx.foreground_executor()
            .block_test(answered_thread)
            .unwrap(),
        OpResult::Done
    ));
    let answered_standalone = cx.update(|cx| {
        HostClient::global(cx).answer_standalone(
            PendingInteractionId("int_standalone".into()),
            "approve".into(),
            cx,
        )
    });
    assert!(matches!(
        cx.foreground_executor()
            .block_test(answered_standalone)
            .unwrap(),
        OpResult::Done
    ));
    server.join().unwrap();
}

#[gpui::test]
async fn remote_client_bridges_events_and_updates_snapshot(cx: &mut TestAppContext) {
    let _data = setup(cx);
    let thread_id = ThreadId("thr_live".into());
    let project_id = ProjectId("prj_live".into());
    let thread = sample_thread("thr_live", "prj_live");
    let expected_event = Event {
        thread_id: thread_id.clone(),
        seq: 1,
        at: Timestamp(1),
        kind: EventKind::Idle,
    };
    let (go_tx, go_rx) = mpsc::channel::<()>();
    let snapshot_thread = thread.clone();
    let server_thread = thread_id.clone();
    let server_event = expected_event.clone();
    let (addr, server) = spawn_server(None, move |mut stream, _reader| {
        write_frame(
            &mut stream,
            &HostFrame::Snapshot {
                generation: 1,
                projects: Vec::new(),
                threads: vec![snapshot_thread.clone()],
                environments: Vec::new(),
                pending: Vec::new(),
            },
        );
        go_rx.recv().unwrap();
        write_frame(
            &mut stream,
            &HostFrame::Event(HostEvent::WorkspaceChanged {
                generation: 2,
                projects: Vec::new(),
                threads: vec![snapshot_thread],
                environments: Vec::new(),
            }),
        );
        write_frame(
            &mut stream,
            &HostFrame::Event(HostEvent::ThreadEvent {
                thread_id: server_thread.clone(),
                event: Box::new(server_event),
            }),
        );
        write_frame(
            &mut stream,
            &HostFrame::Event(HostEvent::ScreenDirty {
                thread_id: server_thread,
                terminal: None,
            }),
        );
    });
    cx.update(|cx| HostClient::connect_remote(loopback(addr, None), cx).unwrap());
    crate::tests::kagan::wait_until(cx, |cx| {
        cx.update(|cx| HostClient::global(cx).snapshot(cx).generation == 1)
    });
    let mut events = cx.update(|cx| HostClient::global(cx).subscribe_events(cx));
    go_tx.send(()).unwrap();
    let CoreEventItem::Event(changed) = events.recv().await else {
        panic!("expected a workspace change");
    };
    assert!(matches!(
        changed.as_ref(),
        kg_core::CoreEvent::WorkspaceChanged { generation: 2 }
    ));
    let snapshot = cx.update(|cx| HostClient::global(cx).snapshot(cx));
    assert_eq!(snapshot.generation, 2);
    assert_eq!(snapshot.threads.len(), 1);
    let CoreEventItem::Event(thread_event) = events.recv().await else {
        panic!("expected a thread event");
    };
    match thread_event.as_ref() {
        kg_core::CoreEvent::ThreadEvent {
            project_id: seen,
            event: seen_event,
        } => {
            assert_eq!(*seen, project_id);
            assert_eq!(seen_event.as_ref(), &expected_event);
        }
        other => panic!("unexpected event {other:?}"),
    }
    let CoreEventItem::Event(screen) = events.recv().await else {
        panic!("expected a screen change");
    };
    assert!(matches!(
        screen.as_ref(),
        kg_core::CoreEvent::ScreenDirty { thread_id: seen, extra: None } if *seen == thread_id
    ));
    server.join().unwrap();
}

#[gpui::test]
async fn remote_client_bumps_generation_when_pending_changes(cx: &mut TestAppContext) {
    let _data = setup(cx);
    let pending = PendingInteraction {
        id: PendingInteractionId("int_pending".into()),
        thread_id: ThreadId("thr_question".into()),
        title: "Allow?".into(),
        options: Vec::new(),
        fields: None,
        detail: None,
        other: false,
        created_at: Timestamp(0),
    };
    let pending_id = pending.id.clone();
    let (go_tx, go_rx) = mpsc::channel::<()>();
    let (addr, server) = spawn_server(None, move |mut stream, _reader| {
        write_frame(
            &mut stream,
            &HostFrame::Snapshot {
                generation: 3,
                projects: Vec::new(),
                threads: Vec::new(),
                environments: Vec::new(),
                pending: Vec::new(),
            },
        );
        go_rx.recv().unwrap();
        write_frame(
            &mut stream,
            &HostFrame::Event(HostEvent::PendingChanged {
                pending: vec![pending],
            }),
        );
    });
    cx.update(|cx| HostClient::connect_remote(loopback(addr, None), cx).unwrap());
    crate::tests::kagan::wait_until(cx, |cx| {
        cx.update(|cx| HostClient::global(cx).snapshot(cx).generation == 3)
    });
    let mut events = cx.update(|cx| HostClient::global(cx).subscribe_events(cx));
    go_tx.send(()).unwrap();
    let CoreEventItem::Event(changed) = events.recv().await else {
        panic!("expected a workspace change");
    };
    assert!(matches!(
        changed.as_ref(),
        kg_core::CoreEvent::WorkspaceChanged { generation: 4 }
    ));
    assert_eq!(
        cx.update(|cx| HostClient::global(cx).snapshot(cx).generation),
        4
    );
    assert!(cx.update(|cx| HostClient::global(cx).needs_a_person(&pending_id, cx)));
    server.join().unwrap();
}

#[gpui::test]
fn remote_client_roundtrips_grid_snapshot(cx: &mut TestAppContext) {
    let _data = setup(cx);
    let thread_id = ThreadId("thr_grid".into());
    let expected = GridSnapshot {
        app_cursor: true,
        bracketed_paste: true,
        ..GridSnapshot::default()
    };
    let server_thread = thread_id.clone();
    let server_grid = expected.clone();
    let (addr, server) = spawn_server(None, move |mut stream, mut reader| {
        let frame: ClientFrame = read_frame(&mut reader);
        let ClientFrame::Grid { id, thread_id, .. } = frame else {
            panic!("expected a grid request");
        };
        assert_eq!(thread_id, server_thread);
        write_frame(
            &mut stream,
            &HostFrame::Grid {
                id,
                grid: Some(server_grid),
            },
        );
    });
    cx.update(|cx| HostClient::connect_remote(loopback(addr, None), cx).unwrap());
    let task = cx.update(|cx| HostClient::global(cx).grid_snapshot(&thread_id, cx));
    let grid = cx.foreground_executor().block_test(task).unwrap();
    assert_eq!(grid, Some(expected));
    server.join().unwrap();
}

#[gpui::test]
fn remote_client_fails_pending_requests_when_host_disconnects(cx: &mut TestAppContext) {
    let _data = setup(cx);
    let (addr, server) = spawn_server(None, |_stream, mut reader| {
        let _: ClientFrame = read_frame(&mut reader);
        let _: ClientFrame = read_frame(&mut reader);
        let _: ClientFrame = read_frame(&mut reader);
    });
    cx.update(|cx| HostClient::connect_remote(loopback(addr, None), cx).unwrap());
    let (first, second) = two_dispatches(cx);
    let grid =
        cx.update(|cx| HostClient::global(cx).grid_snapshot(&ThreadId("thr_grid".into()), cx));
    assert!(matches!(
        cx.foreground_executor().block_test(first).unwrap_err(),
        OpError::Failed(_)
    ));
    assert!(matches!(
        cx.foreground_executor().block_test(second).unwrap_err(),
        OpError::Failed(_)
    ));
    assert!(matches!(
        cx.foreground_executor().block_test(grid).unwrap_err(),
        OpError::Failed(_)
    ));
    server.join().unwrap();
}

#[test]
fn remote_target_debug_redacts_token() {
    let target = loopback("127.0.0.1:4000".parse().unwrap(), Some("top-secret"));
    let debug = format!("{target:?}");
    assert!(!debug.contains("top-secret"));
    assert!(debug.contains("<redacted>"));
}

#[test]
fn read_frame_line_rejects_lines_over_the_frame_limit() {
    let line = vec![b'a'; MAX_FRAME_BYTES + 3];
    let mut reader = BufReader::new(line.as_slice());
    let error = read_frame_line(&mut reader).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
}

#[test]
fn remote_client_refuses_non_loopback_targets() {
    let target = RemoteTarget::Loopback {
        addr: "192.0.2.1:4000".parse().unwrap(),
        token: None,
    };
    let error = RemoteHostClient::connect(target).unwrap_err();
    assert!(matches!(error, OpError::Invalid(_)));
}

#[gpui::test]
fn remote_client_cancels_questions(cx: &mut TestAppContext) {
    let _data = setup(cx);
    let thread_id = ThreadId("thr_question".into());
    let interaction_id = PendingInteractionId("int_question".into());
    let server_thread = thread_id.clone();
    let server_interaction = interaction_id.clone();
    let (addr, server) = spawn_server(None, move |mut stream, mut reader| {
        let frame: ClientFrame = read_frame(&mut reader);
        let ClientFrame::CancelQuestion {
            id,
            thread_id,
            interaction_id,
        } = frame
        else {
            panic!("expected a cancel question");
        };
        assert_eq!(thread_id, server_thread);
        assert_eq!(interaction_id, server_interaction);
        reply_done(&mut stream, id);
    });
    cx.update(|cx| HostClient::connect_remote(loopback(addr, None), cx).unwrap());
    let cancelled =
        cx.update(|cx| HostClient::global(cx).cancel_question(&thread_id, interaction_id, cx));
    assert!(matches!(
        cx.foreground_executor().block_test(cancelled).unwrap(),
        OpResult::Done
    ));
    server.join().unwrap();
}

#[cfg(unix)]
#[gpui::test]
fn remote_client_connects_over_unix_socket(cx: &mut TestAppContext) {
    let _data = setup(cx);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("host.sock");
    let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        handshake(&mut reader, &mut stream, None);
        write_frame(
            &mut stream,
            &HostFrame::Snapshot {
                generation: 42,
                projects: Vec::new(),
                threads: Vec::new(),
                environments: Vec::new(),
                pending: Vec::new(),
            },
        );
    });
    cx.update(|cx| {
        HostClient::connect_remote(RemoteTarget::UnixSocket(path), cx).unwrap();
    });
    crate::tests::kagan::wait_until(cx, |cx| {
        cx.update(|cx| HostClient::global(cx).snapshot(cx).generation == 42)
    });
    server.join().unwrap();
}

fn grid_line(grid: &kg_core::Grid, row: usize) -> String {
    match grid.lines.get(row) {
        Some(line) => line.iter().map(|cell| cell.c).collect(),
        None => String::new(),
    }
}

fn compact_line(text: &str) -> CompactGrid {
    CompactGrid {
        rows: vec![CompactRow {
            spans: vec![StyledSpan {
                text: text.into(),
                ..StyledSpan::default()
            }],
        }],
        ..CompactGrid::default()
    }
}

#[gpui::test]
fn remote_client_themes_dir_is_local_and_never_panics(cx: &mut TestAppContext) {
    let _data = setup(cx);
    let (done_tx, done_rx) = mpsc::channel::<()>();
    let (addr, server) = spawn_server(None, move |_, _| {
        let _ = done_rx.recv();
    });
    cx.update(|cx| HostClient::connect_remote(loopback(addr, None), cx).unwrap());
    cx.update(|cx| {
        let themes = HostClient::global(cx).themes_dir(cx);
        assert!(themes.is_absolute());
        assert_eq!(
            themes.file_name().and_then(|name| name.to_str()),
            Some("themes")
        );
    });
    done_tx.send(()).unwrap();
    server.join().unwrap();
}

#[gpui::test]
fn remote_client_wake_shown_dispatches_wake(cx: &mut TestAppContext) {
    let _data = setup(cx);
    let thread_id = ThreadId("thr_wake".into());
    let expected = thread_id.clone();
    let (done_tx, done_rx) = mpsc::channel::<()>();
    let (addr, server) = spawn_server(None, move |mut stream, mut reader| {
        let frame: ClientFrame = read_frame(&mut reader);
        let ClientFrame::Dispatch { id, op } = frame else {
            panic!("expected a dispatch");
        };
        assert_eq!(
            *op,
            Op::Thread(ThreadOp::Wake {
                thread_id: expected
            })
        );
        reply_done(&mut stream, id);
        let _ = done_rx.recv();
    });
    cx.update(|cx| HostClient::connect_remote(loopback(addr, None), cx).unwrap());
    let task = cx.update(|cx| HostClient::global(cx).wake_shown(&thread_id, cx));
    cx.foreground_executor().block_test(task).unwrap();
    done_tx.send(()).unwrap();
    server.join().unwrap();
}

#[gpui::test]
fn remote_client_keeps_device_local_preferences_local(cx: &mut TestAppContext) {
    let _data = setup(cx);
    let (done_tx, done_rx) = mpsc::channel::<()>();
    let (addr, server) = spawn_server(None, move |mut stream, mut reader| {
        let frame: ClientFrame = read_frame(&mut reader);
        let ClientFrame::Dispatch { id, op } = frame else {
            panic!("expected a dispatch");
        };
        let Op::Preference(PreferenceOp::Set { key, value }) = *op else {
            panic!("expected a shared preference write");
        };
        assert_eq!(key, prefs::CONFIRM_ARCHIVE);
        assert_eq!(value, json!(true));
        write_frame(
            &mut stream,
            &HostFrame::Reply {
                id,
                result: FrameResult::Ok(Box::new(OpResult::Setting(value))),
            },
        );
        let _ = done_rx.recv();
    });
    cx.update(|cx| HostClient::connect_remote(loopback(addr, None), cx).unwrap());
    let set_local = cx.update(|cx| {
        HostClient::global(cx).dispatch(
            Op::Preference(PreferenceOp::Set {
                key: prefs::DENSITY.into(),
                value: json!("compact"),
            }),
            cx,
        )
    });
    assert_eq!(
        cx.foreground_executor().block_test(set_local).unwrap(),
        OpResult::Setting(json!("compact"))
    );
    let get_local = cx.update(|cx| {
        HostClient::global(cx).dispatch(
            Op::Preference(PreferenceOp::Get {
                key: prefs::DENSITY.into(),
            }),
            cx,
        )
    });
    assert_eq!(
        cx.foreground_executor().block_test(get_local).unwrap(),
        OpResult::Setting(json!("compact"))
    );
    let set_shared = cx.update(|cx| {
        HostClient::global(cx).dispatch(
            Op::Preference(PreferenceOp::Set {
                key: prefs::CONFIRM_ARCHIVE.into(),
                value: json!(true),
            }),
            cx,
        )
    });
    assert_eq!(
        cx.foreground_executor().block_test(set_shared).unwrap(),
        OpResult::Setting(json!(true))
    );
    done_tx.send(()).unwrap();
    server.join().unwrap();
}

#[gpui::test]
fn remote_client_caches_and_updates_grids(cx: &mut TestAppContext) {
    let _data = setup(cx);
    let thread_id = ThreadId("thr_grid_cache".into());
    let server_thread = thread_id.clone();
    let (done_tx, done_rx) = mpsc::channel::<()>();
    let (addr, server) = spawn_server(None, move |mut stream, mut reader| {
        let frame: ClientFrame = read_frame(&mut reader);
        let ClientFrame::Grid { id, thread_id, .. } = frame else {
            panic!("expected a grid request");
        };
        assert_eq!(thread_id, server_thread);
        write_frame(
            &mut stream,
            &HostFrame::Grid {
                id,
                grid: Some(GridSnapshot::default()),
            },
        );
        let _ = done_rx.recv();
    });
    let remote = RemoteHostClient::connect(loopback(addr, None)).unwrap();
    cx.update(|cx| HostClient::install_remote(remote.clone(), cx));
    cx.update(|cx| {
        let client = HostClient::global(cx);
        assert!(client.grid(&thread_id, None, cx).is_none());
    });
    crate::tests::kagan::wait_until(cx, |cx| {
        cx.update(|cx| HostClient::global(cx).grid(&thread_id, None, cx).is_some())
    });
    remote.apply_compact_grid(&thread_id, None, &compact_line("hello"));
    let grid = remote.grid(&thread_id, None).expect("cached grid");
    assert_eq!(grid_line(&grid, 0), "hello");
    let update = GridUpdate {
        rows: vec![GridRowDiff {
            row: 0,
            spans: vec![StyledSpan {
                text: "bye".into(),
                ..StyledSpan::default()
            }],
        }],
        ..GridUpdate::default()
    };
    remote.apply_grid_update(&thread_id, None, &update);
    cx.update(|cx| {
        let client = HostClient::global(cx);
        let grid = client.grid(&thread_id, None, cx).expect("updated grid");
        assert_eq!(grid_line(&grid, 0), "bye");
    });
    remote.apply_compact_grid(&thread_id, Some(2), &compact_line("extra"));
    assert_eq!(
        grid_line(&remote.grid(&thread_id, Some(2)).unwrap(), 0),
        "extra"
    );
    assert!(remote.grid(&thread_id, Some(1)).is_none());
    done_tx.send(()).unwrap();
    server.join().unwrap();
}

#[gpui::test]
fn remote_client_reads_cached_runtime_state(cx: &mut TestAppContext) {
    let _data = setup(cx);
    let thread_id = ThreadId("thr_runtime".into());
    let (done_tx, done_rx) = mpsc::channel::<()>();
    let (addr, server) = spawn_server(None, move |mut stream, _reader| {
        write_frame(
            &mut stream,
            &snapshot(1, vec![sample_thread("thr_runtime", "prj")], Vec::new()),
        );
        let _ = done_rx.recv();
    });
    let remote = RemoteHostClient::connect(loopback(addr, None)).unwrap();
    cx.update(|cx| HostClient::install_remote(remote.clone(), cx));
    crate::tests::kagan::wait_until(cx, |cx| {
        cx.update(|cx| HostClient::global(cx).snapshot(cx).generation == 1)
    });
    let runtime = ThreadRuntime {
        busy: true,
        resting: true,
        ended: true,
        recovery: Some("recover".into()),
        end_line: Some("ended".into()),
        stopped_line: Some("stopped".into()),
        queued: 2,
        extras: vec![4],
        forks: 3,
    };
    remote.apply_thread_runtime(&thread_id, runtime.clone());
    cx.update(|cx| {
        let client = HostClient::global(cx);
        assert_eq!(remote.runtime(&thread_id), Some(runtime));
        assert_eq!(
            client.thread_state(&thread_id, cx),
            Some((ThreadStatus::Idle, true))
        );
        assert!(client.resting(&thread_id, cx));
        assert!(client.recovery(&thread_id, cx));
        assert_eq!(client.end_line(&thread_id, cx).as_deref(), Some("ended"));
        assert_eq!(
            client.stopped_line(&thread_id, cx).as_deref(),
            Some("stopped")
        );
        assert_eq!(client.queued(&thread_id, cx).len(), 2);
        assert_eq!(
            client.extras(&thread_id, cx),
            Some(vec![ExtraTerminal {
                number: 4,
                title: None,
            }])
        );
        assert!(matches!(
            client.forks(&thread_id, cx),
            Forks::Session { before } if before.len() == 3
        ));
        let thread = client.thread(&thread_id, cx).expect("thread");
        assert_eq!(client.thread_indicator(&thread, cx), ThreadIndicator::Idle);
    });
    remote.apply_thread_runtime(
        &thread_id,
        ThreadRuntime {
            busy: false,
            resting: false,
            ended: true,
            ..ThreadRuntime::default()
        },
    );
    cx.update(|cx| {
        let client = HostClient::global(cx);
        let thread = client.thread(&thread_id, cx).expect("thread");
        assert_eq!(client.thread_indicator(&thread, cx), ThreadIndicator::Ended);
    });
    done_tx.send(()).unwrap();
    server.join().unwrap();
}

#[gpui::test]
fn remote_client_workspace_changed_updates_live_status(cx: &mut TestAppContext) {
    let _data = setup(cx);
    let a_id = ThreadId("thr_a".into());
    let b_id = ThreadId("thr_b".into());
    let mut a_active = sample_thread("thr_a", "prj");
    a_active.status = ThreadStatus::Active;
    a_active.last_read_at = Some(Timestamp(0));
    let mut b_idle = sample_thread("thr_b", "prj");
    b_idle.last_read_at = Some(Timestamp(0));
    let a_idle = Thread {
        status: ThreadStatus::Idle,
        ..a_active.clone()
    };
    let b_active = Thread {
        status: ThreadStatus::Active,
        ..b_idle.clone()
    };
    let (go_tx, go_rx) = mpsc::channel::<()>();
    let (initial_a, initial_b) = (a_active.clone(), b_idle.clone());
    let (idle_a, idle_b) = (a_idle.clone(), b_idle.clone());
    let (next_a, next_b) = (a_idle, b_active);
    let (addr, server) = spawn_server(None, move |mut stream, _reader| {
        write_frame(
            &mut stream,
            &snapshot(1, vec![initial_a, initial_b], Vec::new()),
        );
        go_rx.recv().unwrap();
        write_frame(
            &mut stream,
            &HostFrame::Event(HostEvent::WorkspaceChanged {
                generation: 2,
                projects: Vec::new(),
                threads: vec![idle_a, idle_b],
                environments: Vec::new(),
            }),
        );
        go_rx.recv().unwrap();
        write_frame(
            &mut stream,
            &HostFrame::Event(HostEvent::WorkspaceChanged {
                generation: 3,
                projects: Vec::new(),
                threads: vec![next_a, next_b],
                environments: Vec::new(),
            }),
        );
    });
    let remote = RemoteHostClient::connect(loopback(addr, None)).unwrap();
    cx.update(|cx| HostClient::install_remote(remote, cx));
    crate::tests::kagan::wait_until(cx, |cx| {
        cx.update(|cx| HostClient::global(cx).snapshot(cx).generation == 1)
    });
    go_tx.send(()).unwrap();
    crate::tests::kagan::wait_until(cx, |cx| {
        cx.update(|cx| HostClient::global(cx).snapshot(cx).generation == 2)
    });
    cx.update(|cx| {
        let client = HostClient::global(cx);
        assert_eq!(client.busy_threads(cx), 0);
        for id in [&a_id, &b_id] {
            assert_eq!(
                client.thread_state(id, cx),
                Some((ThreadStatus::Idle, false))
            );
            let thread = client.thread(id, cx).expect("thread");
            assert_eq!(client.thread_indicator(&thread, cx), ThreadIndicator::Idle);
        }
    });
    go_tx.send(()).unwrap();
    crate::tests::kagan::wait_until(cx, |cx| {
        cx.update(|cx| HostClient::global(cx).snapshot(cx).generation == 3)
    });
    cx.update(|cx| {
        let client = HostClient::global(cx);
        assert_eq!(client.busy_threads(cx), 1);
        assert_eq!(
            client.thread_state(&a_id, cx),
            Some((ThreadStatus::Idle, false))
        );
        assert_eq!(
            client.thread_state(&b_id, cx),
            Some((ThreadStatus::Active, true))
        );
        let a = client.thread(&a_id, cx).expect("thread a");
        let b = client.thread(&b_id, cx).expect("thread b");
        assert_eq!(client.thread_indicator(&a, cx), ThreadIndicator::Idle);
        assert_eq!(client.thread_indicator(&b, cx), ThreadIndicator::Working);
    });
    server.join().unwrap();
}

#[gpui::test]
fn remote_client_applies_workspace_deltas_and_approvals(cx: &mut TestAppContext) {
    let _data = setup(cx);
    let (done_tx, done_rx) = mpsc::channel::<()>();
    let (addr, server) = spawn_server(None, move |mut stream, _reader| {
        write_frame(&mut stream, &snapshot(1, Vec::new(), Vec::new()));
        let _ = done_rx.recv();
    });
    let remote = RemoteHostClient::connect(loopback(addr, None)).unwrap();
    cx.update(|cx| HostClient::install_remote(remote.clone(), cx));
    crate::tests::kagan::wait_until(cx, |cx| {
        cx.update(|cx| HostClient::global(cx).snapshot(cx).generation == 1)
    });
    let delta = WorkspaceDelta {
        generation: 2,
        upserted_sections: vec![Section {
            id: SectionId("sec_one".into()),
            name: "One".into(),
        }],
        upserted_saved_programs: vec![SavedProgram {
            name: "agent".into(),
            line: "claude --acp".into(),
            pinned: false,
            acp: true,
            icon: None,
        }],
        ..WorkspaceDelta::default()
    };
    remote.apply_workspace_delta(&delta);
    let approval_id = PendingInteractionId("approval_one".into());
    remote.apply_approvals(vec![Approval {
        id: approval_id.clone(),
        title: "Allow?".into(),
        detail: None,
        options: Vec::new(),
    }]);
    cx.update(|cx| {
        let client = HostClient::global(cx);
        let snapshot = client.snapshot(cx);
        assert_eq!(snapshot.generation, 3);
        assert_eq!(snapshot.sections.len(), 1);
        assert_eq!(snapshot.saved_programs.len(), 1);
        assert!(client.is_saved_acp("claude --acp", cx));
        assert_eq!(client.sidebar(cx).sections.len(), 1);
        assert_eq!(client.approvals(cx).len(), 1);
        assert!(client.needs_a_person(&approval_id, cx));
    });
    done_tx.send(()).unwrap();
    server.join().unwrap();
}

#[gpui::test]
fn remote_client_reconnects_and_resyncs(cx: &mut TestAppContext) {
    let _data = setup(cx);
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let (done_tx, done_rx) = mpsc::channel::<()>();
    let server = thread::spawn(move || {
        for generation in [1u64, 2u64] {
            let (stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(10)))
                .unwrap();
            let mut writer = stream.try_clone().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            handshake(&mut reader, &mut writer, None);
            write_frame(
                &mut writer,
                &snapshot(
                    generation,
                    vec![sample_thread("thr_resync", "prj")],
                    Vec::new(),
                ),
            );
            if generation == 2 {
                let _ = done_rx.recv();
            }
        }
    });
    cx.update(|cx| HostClient::connect_remote(loopback(addr, None), cx).unwrap());
    crate::tests::kagan::wait_until(cx, |cx| {
        cx.update(|cx| HostClient::global(cx).snapshot(cx).generation == 2)
    });
    done_tx.send(()).unwrap();
    server.join().unwrap();
}

#[gpui::test]
fn remote_client_separates_host_generation_from_ui_revision(cx: &mut TestAppContext) {
    let _data = setup(cx);
    let pending = PendingInteraction {
        id: PendingInteractionId("int_generation".into()),
        thread_id: ThreadId("thr_pending".into()),
        title: "Allow?".into(),
        options: Vec::new(),
        fields: None,
        detail: None,
        other: false,
        created_at: Timestamp(0),
    };
    let thread = sample_thread("thr_delta", "prj");
    let server_thread = thread.clone();
    let (pending_tx, pending_rx) = mpsc::channel::<()>();
    let (delta_tx, delta_rx) = mpsc::channel::<()>();
    let (done_tx, done_rx) = mpsc::channel::<()>();
    let (addr, server) = spawn_server(None, move |mut stream, _reader| {
        write_frame(&mut stream, &snapshot(5, Vec::new(), Vec::new()));
        pending_rx.recv().unwrap();
        write_frame(
            &mut stream,
            &HostFrame::Event(HostEvent::PendingChanged {
                pending: vec![pending],
            }),
        );
        delta_rx.recv().unwrap();
        write_frame(
            &mut stream,
            &HostFrame::Event(HostEvent::WorkspaceDelta(WorkspaceDelta {
                generation: 5,
                upserted_threads: vec![server_thread],
                ..WorkspaceDelta::default()
            })),
        );
        let _ = done_rx.recv();
    });
    let remote = RemoteHostClient::connect(loopback(addr, None)).unwrap();
    cx.update(|cx| HostClient::install_remote(remote.clone(), cx));
    crate::tests::kagan::wait_until(cx, |_| remote.host_generation() == 5);
    assert_eq!(remote.ui_revision(), 5);
    assert_eq!(remote.snapshot().generation, 5);
    pending_tx.send(()).unwrap();
    crate::tests::kagan::wait_until(cx, |_| !remote.pending_interactions().is_empty());
    assert_eq!(remote.host_generation(), 5);
    assert_eq!(remote.ui_revision(), 6);
    assert_eq!(remote.snapshot().generation, 6);
    delta_tx.send(()).unwrap();
    let delta_id = ThreadId("thr_delta".into());
    crate::tests::kagan::wait_until(cx, |_| remote.thread(&delta_id).is_some());
    assert_eq!(remote.host_generation(), 5);
    assert_eq!(remote.ui_revision(), 6);
    assert_eq!(remote.snapshot().generation, 6);
    done_tx.send(()).unwrap();
    server.join().unwrap();
}

#[gpui::test]
fn remote_client_replays_topics_after_reconnect(cx: &mut TestAppContext) {
    let _data = setup(cx);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let (topics_tx, topics_rx) = mpsc::channel::<Vec<Topic>>();
    let server = thread::spawn(move || {
        for generation in [1u64, 2u64] {
            let (stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(10)))
                .unwrap();
            let mut writer = stream.try_clone().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let hello: ClientHello = read_frame(&mut reader);
            assert_eq!(hello.protocol, PROTOCOL_VERSION);
            write_frame(
                &mut writer,
                &ServerHello {
                    protocol: PROTOCOL_VERSION,
                    host_id: "test-host".into(),
                    version: "0.0.0".into(),
                    capabilities: Vec::new(),
                    capabilities_v2: None,
                },
            );
            let subscribe: ClientFrame = read_frame(&mut reader);
            let ClientFrame::Subscribe { topics, since_seq } = subscribe else {
                panic!("expected subscribe");
            };
            assert!(since_seq.is_none());
            topics_tx.send(topics).unwrap();
            write_frame(&mut writer, &snapshot(generation, Vec::new(), Vec::new()));
        }
    });
    let topics = TopicSet::new([
        Topic::Workspace,
        Topic::Notifications,
        Topic::ThreadEvents {
            thread_id: ThreadId("thr_topic".into()),
        },
    ]);
    let expected = topics.topics().to_vec();
    let remote = RemoteHostClient::connect_with_config(
        loopback(addr, None),
        RemoteConfig::new().with_topics(topics),
    )
    .unwrap();
    cx.update(|cx| HostClient::install_remote(remote.clone(), cx));
    crate::tests::kagan::wait_until(cx, |_| remote.snapshot().generation == 1);
    crate::tests::kagan::wait_until(cx, |_| remote.snapshot().generation == 2);
    let first = topics_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    let second = topics_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(first, expected);
    assert_eq!(second, expected);
    server.join().unwrap();
}

#[gpui::test]
fn remote_client_stops_reconnecting_on_auth_failure(cx: &mut TestAppContext) {
    let _data = setup(cx);
    cx.executor().allow_parking();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let extra = Arc::new(AtomicUsize::new(0));
    let extra_server = Arc::clone(&extra);
    let server = thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let mut writer = stream.try_clone().unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        handshake(&mut reader, &mut writer, None);
        write_frame(&mut writer, &snapshot(1, Vec::new(), Vec::new()));
        drop(writer);
        drop(reader);
        drop(stream);
        let (stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let mut writer = stream.try_clone().unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let _hello: ClientHello = read_frame(&mut reader);
        write_frame(
            &mut writer,
            &OpError::Invalid("the device token was revoked".into()),
        );
        drop(writer);
        drop(reader);
        drop(stream);
        listener.set_nonblocking(true).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_millis(400);
        while std::time::Instant::now() < deadline {
            match listener.accept() {
                Ok((stream, _)) => {
                    extra_server.fetch_add(1, Ordering::SeqCst);
                    drop(stream);
                }
                Err(_) => thread::sleep(Duration::from_millis(20)),
            }
        }
    });
    let remote = RemoteHostClient::connect(loopback(addr, None)).unwrap();
    cx.update(|cx| HostClient::install_remote(remote.clone(), cx));
    crate::tests::kagan::wait_until(cx, |_| remote.snapshot().generation == 1);
    crate::tests::kagan::wait_until(cx, |_| {
        remote.connection_state() == ConnectionState::AuthFailed
    });
    server.join().unwrap();
    assert_eq!(extra.load(Ordering::SeqCst), 0);
}

#[gpui::test]
fn remote_client_handles_extended_host_events_without_reconnecting(cx: &mut TestAppContext) {
    let _data = setup(cx);
    let thread = sample_thread("thr_events", "prj");
    let server_thread = thread.clone();
    let notification_thread = thread.id.clone();
    let (done_tx, done_rx) = mpsc::channel::<()>();
    let (addr, server) = spawn_server(None, move |mut stream, mut reader| {
        write_frame(&mut stream, &snapshot(1, Vec::new(), Vec::new()));
        write_frame(
            &mut stream,
            &HostFrame::Event(HostEvent::Notification(NotificationEvent {
                thread_id: notification_thread,
                kind: "turn_ended".into(),
                title: "Done".into(),
                body: String::new(),
                at: Timestamp(1),
            })),
        );
        write_frame(
            &mut stream,
            &HostFrame::Event(HostEvent::PreferenceChanged(PreferenceDelta {
                key: prefs::DENSITY.into(),
                value: json!("compact"),
            })),
        );
        write_frame(
            &mut stream,
            &HostFrame::Event(HostEvent::GridUpdate(GridUpdate::default())),
        );
        write_frame(
            &mut stream,
            &HostFrame::Event(HostEvent::WorkspaceDelta(WorkspaceDelta {
                generation: 2,
                upserted_threads: vec![server_thread],
                ..WorkspaceDelta::default()
            })),
        );
        let frame: ClientFrame = read_frame(&mut reader);
        let ClientFrame::Dispatch { id, .. } = frame else {
            panic!("expected dispatch");
        };
        reply_done(&mut stream, id);
        let _ = done_rx.recv();
    });
    let remote = RemoteHostClient::connect(loopback(addr, None)).unwrap();
    cx.update(|cx| HostClient::install_remote(remote.clone(), cx));
    let id = ThreadId("thr_events".into());
    crate::tests::kagan::wait_until(cx, |_| remote.thread(&id).is_some());
    assert_eq!(remote.connection_state(), ConnectionState::Connected);
    let task = cx.update(|cx| {
        HostClient::global(cx).dispatch(
            Op::Preference(PreferenceOp::Get {
                key: prefs::CONFIRM_ARCHIVE.into(),
            }),
            cx,
        )
    });
    assert!(matches!(
        cx.foreground_executor().block_test(task).unwrap(),
        OpResult::Done
    ));
    assert_eq!(remote.connection_state(), ConnectionState::Connected);
    done_tx.send(()).unwrap();
    server.join().unwrap();
}

#[gpui::test]
fn remote_client_dispatches_cancel_and_approve_setup(cx: &mut TestAppContext) {
    let _data = setup(cx);
    let thread_id = ThreadId("thr_setup".into());
    let interaction_id = PendingInteractionId("int_setup".into());
    let project_id = ProjectId("prj_setup".into());
    let server_thread = thread_id.clone();
    let server_interaction = interaction_id.clone();
    let server_project = project_id.clone();
    let (addr, server) = spawn_server(None, move |mut stream, mut reader| {
        let frame: ClientFrame = read_frame(&mut reader);
        let ClientFrame::CancelQuestion {
            id,
            thread_id,
            interaction_id,
        } = frame
        else {
            panic!("expected cancel question");
        };
        assert_eq!(thread_id, server_thread);
        assert_eq!(interaction_id, server_interaction);
        reply_done(&mut stream, id);
        let frame: ClientFrame = read_frame(&mut reader);
        let ClientFrame::ApproveSetup {
            id,
            project_id,
            hash,
            run,
            receipt,
        } = frame
        else {
            panic!("expected approve setup");
        };
        assert_eq!(project_id, server_project);
        assert_eq!(hash, "setup-hash");
        assert!(run);
        assert!(receipt.is_none());
        reply_done(&mut stream, id);
    });
    cx.update(|cx| HostClient::connect_remote(loopback(addr, None), cx).unwrap());
    let cancelled = cx.update(|cx| {
        HostClient::global(cx).cancel_question(&thread_id, interaction_id.clone(), cx)
    });
    assert!(matches!(
        cx.foreground_executor().block_test(cancelled).unwrap(),
        OpResult::Done
    ));
    let approved =
        cx.update(|cx| HostClient::global(cx).approve_setup(project_id, "setup-hash", true, cx));
    cx.foreground_executor()
        .block_test(approved)
        .expect("approve setup");
    server.join().unwrap();
}

fn noise_server(
    listener: &TcpListener,
    server_key: &SigningKeypair,
    device_pub: VerifyingPubkey,
    host_id: HostId,
    expected_topics: &[Topic],
) -> [u8; 32] {
    let (stream, _) = listener.accept().unwrap();
    stream.set_nodelay(true).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let mut noise = NoiseStream::accept_ik(stream, server_key).unwrap();
    let handshake_hash = noise.handshake_hash();
    let hello: ClientHello = decode_line(&noise.read_frame_line().unwrap().unwrap()).unwrap();
    assert_eq!(hello.role, ClientRole::Ui);
    noise
        .write_frame_line(&ServerHello {
            protocol: PROTOCOL_VERSION,
            host_id: "test-host".into(),
            version: "0.0.0".into(),
            capabilities: Vec::new(),
            capabilities_v2: None,
        })
        .unwrap();
    let subscribe: ClientFrame = decode_line(&noise.read_frame_line().unwrap().unwrap()).unwrap();
    let ClientFrame::Subscribe { topics, since_seq } = subscribe else {
        panic!("expected subscribe");
    };
    assert!(since_seq.is_none());
    assert_eq!(topics.as_slice(), expected_topics);
    let answer: ClientFrame = decode_line(&noise.read_frame_line().unwrap().unwrap()).unwrap();
    let ClientFrame::PersonAnswer {
        id,
        target,
        option_id,
        fields,
        receipt,
    } = answer
    else {
        panic!("expected person answer");
    };
    assert_eq!(
        target,
        AnswerTarget::Standalone {
            interaction_id: PendingInteractionId("int_noise".into()),
        }
    );
    assert_eq!(option_id, "approve");
    assert!(fields.is_empty());
    let receipt = receipt.expect("answer receipt");
    receipt
        .verify(&device_pub, &host_id, &handshake_hash)
        .unwrap();
    assert_eq!(receipt.interaction_id, "int_noise");
    assert_eq!(receipt.option_id, "approve");
    noise
        .write_frame_line(&HostFrame::Reply {
            id,
            result: FrameResult::Ok(Box::new(OpResult::Done)),
        })
        .unwrap();
    let setup: ClientFrame = decode_line(&noise.read_frame_line().unwrap().unwrap()).unwrap();
    let ClientFrame::ApproveSetup {
        id,
        project_id,
        hash,
        run,
        receipt,
    } = setup
    else {
        panic!("expected approve setup");
    };
    assert_eq!(project_id, ProjectId("prj_noise".into()));
    assert_eq!(hash, "setup-hash");
    assert!(run);
    let receipt = receipt.expect("setup receipt");
    receipt
        .verify(&device_pub, &host_id, &handshake_hash)
        .unwrap();
    assert_eq!(receipt.interaction_id, "setup-hash");
    noise
        .write_frame_line(&HostFrame::Reply {
            id,
            result: FrameResult::Ok(Box::new(OpResult::Done)),
        })
        .unwrap();
    handshake_hash
}

#[gpui::test]
fn remote_client_uses_noise_ik_and_signs_approval_receipts(cx: &mut TestAppContext) {
    let _data = setup(cx);
    let server_key = SigningKeypair::from_seed([21u8; 32]);
    let host_id = server_key.verifying_key().host_id();
    let device_key = SigningKeypair::from_seed([22u8; 32]);
    let device_pub = device_key.verifying_key();
    let expected_topics = TopicSet::default().topics().to_vec();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        noise_server(
            &listener,
            &server_key,
            device_pub,
            host_id,
            &expected_topics,
        )
    });
    let config = RemoteConfig::new().with_identity(device_key, host_id);
    let remote = RemoteHostClient::connect_with_config(loopback(addr, None), config).unwrap();
    let client_hash = remote.handshake_hash().expect("noise handshake hash");
    cx.update(|cx| HostClient::install_remote(remote.clone(), cx));
    let answered = cx.update(|cx| {
        HostClient::global(cx).answer_standalone(
            PendingInteractionId("int_noise".into()),
            "approve".into(),
            cx,
        )
    });
    assert!(matches!(
        cx.foreground_executor().block_test(answered).unwrap(),
        OpResult::Done
    ));
    let approved = cx.update(|cx| {
        HostClient::global(cx).approve_setup(ProjectId("prj_noise".into()), "setup-hash", true, cx)
    });
    cx.foreground_executor()
        .block_test(approved)
        .expect("approve setup");
    let server_hash = server.join().unwrap();
    assert_eq!(client_hash, server_hash);
}

#[gpui::test]
fn remote_client_survives_partial_frame_across_read_timeout(cx: &mut TestAppContext) {
    let _data = setup(cx);
    let frame = encode_line(&HostFrame::Snapshot {
        generation: 9,
        projects: Vec::new(),
        threads: Vec::new(),
        environments: Vec::new(),
        pending: Vec::new(),
    })
    .unwrap();
    let mut bytes = frame.into_bytes();
    bytes.push(b'\n');
    let split = bytes.len() / 2;
    let first = bytes[..split].to_vec();
    let second = bytes[split..].to_vec();
    let (addr, server) = spawn_server(None, move |mut stream, _reader| {
        stream.write_all(&first).unwrap();
        stream.flush().unwrap();
        thread::sleep(Duration::from_millis(5500));
        stream.write_all(&second).unwrap();
        stream.flush().unwrap();
    });
    cx.update(|cx| HostClient::connect_remote(loopback(addr, None), cx).unwrap());
    crate::tests::kagan::wait_until(cx, |cx| {
        cx.update(|cx| HostClient::global(cx).snapshot(cx).generation == 9)
    });
    server.join().unwrap();
}

#[test]
fn reconnect_backoff_is_jittered_and_bounded() {
    let low = super::remote::backoff_delay(0, 0);
    assert_eq!(low, Duration::from_millis(75));
    for entropy in [0u64, 1, 7, 99, u64::MAX] {
        let delay = super::remote::backoff_delay(0, entropy);
        assert!((Duration::from_millis(75)..=Duration::from_millis(125)).contains(&delay));
    }
    for attempt in 0..40 {
        for entropy in [0u64, 1, 7, 99, u64::MAX] {
            let delay = super::remote::backoff_delay(attempt, entropy);
            assert!(delay >= Duration::from_millis(75));
            assert!(delay <= Duration::from_secs(15));
        }
    }
    let capped = super::remote::backoff_delay(30, 0);
    assert!(capped >= Duration::from_millis(11_250));
    assert!(capped <= Duration::from_secs(15));
}
