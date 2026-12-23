use std::collections::BTreeMap;
use std::io::{BufReader, Write};
use std::sync::Arc;
use std::sync::mpsc;
#[cfg(unix)]
use std::thread;
#[cfg(unix)]
use std::time::Duration;

use gpui::{Task, TestAppContext};
use kg_core::CoreEventItem;
use kg_domain::{
    Event, EventKind, Link, MessageOrigin, Op, OpError, OpResult, PendingInteraction,
    PendingInteractionId, PluginId, PreferenceOp, ProjectId, Thread, ThreadId, ThreadIndicator,
    ThreadMark, ThreadNotify, ThreadStatus, Timestamp, Visibility, prefs,
};
use kg_protocol::{
    AnswerTarget, ClientFrame, FrameResult, GridSnapshot, HostEvent, HostFrame, MAX_FRAME_BYTES,
    read_frame_line,
};
use serde_json::{Value, json};

#[cfg(unix)]
use super::support_test::handshake;
use super::support_test::{loopback, read_frame, spawn_server, write_frame};
use super::{HostClient, RemoteHostClient, RemoteTarget};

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
                key: prefs::DENSITY.into(),
            }),
            cx,
        )
    });
    let second = cx.update(|cx| {
        HostClient::global(cx).dispatch(
            Op::Preference(PreferenceOp::Get {
                key: prefs::CONFIRM_ARCHIVE.into(),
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
fn remote_client_refuses_custom_message_origins(cx: &mut TestAppContext) {
    let _data = setup(cx);
    let (addr, server) = spawn_server(None, |mut stream, mut reader| {
        let frame: ClientFrame = read_frame(&mut reader);
        let ClientFrame::Dispatch { id, .. } = frame else {
            panic!("expected a dispatch");
        };
        reply_done(&mut stream, id);
    });
    cx.update(|cx| HostClient::connect_remote(loopback(addr, None), cx).unwrap());
    let origin = MessageOrigin::Plugin {
        plugin_id: PluginId("dev.test.plugin".into()),
        user_gesture: true,
    };
    let refused =
        cx.update(|cx| HostClient::global(cx).dispatch_with_origin(Op::Sidebar, origin, cx));
    let error = cx.foreground_executor().block_test(refused).unwrap_err();
    assert!(
        matches!(error, OpError::Invalid(ref message) if message.contains("not supported")),
        "{error:?}"
    );
    let normal = cx.update(|cx| HostClient::global(cx).dispatch(Op::Sidebar, cx));
    assert!(matches!(
        cx.foreground_executor().block_test(normal).unwrap(),
        OpResult::Done
    ));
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
        let ClientFrame::Grid { id, thread_id } = frame else {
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
fn remote_client_refuses_cancelling_questions(cx: &mut TestAppContext) {
    let _data = setup(cx);
    let (addr, server) = spawn_server(None, |_, _| {});
    cx.update(|cx| HostClient::connect_remote(loopback(addr, None), cx).unwrap());
    let cancelled = cx.update(|cx| {
        HostClient::global(cx).cancel_question(
            &ThreadId("thr_question".into()),
            PendingInteractionId("int_question".into()),
            cx,
        )
    });
    let error = cx.foreground_executor().block_test(cancelled).unwrap_err();
    assert!(matches!(error, OpError::Invalid(message) if message.contains("not supported")));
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
