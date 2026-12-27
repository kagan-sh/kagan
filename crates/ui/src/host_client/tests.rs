use std::collections::BTreeMap;
use std::sync::Arc;

use gpui::{AppContext as _, Subscription, Task, TestAppContext};
use kg_core::{ConfirmRole, CoreEvent, CoreEventBus, CoreEventItem, Workspace, WorkspaceEvent};
use kg_domain::{
    AskField, Event, EventKind, Op, OpError, OpResult, PreferenceOp, ProjectId, ThreadId, ThreadOp,
    Timestamp, prefs,
};
use kg_protocol::{ClientFrame, FrameResult, HostFrame};
use serde_json::json;

use super::events::{HostEvents, workspace_event};
use super::support_test::{loopback, read_frame, spawn_server, write_frame};
use super::{HostClient, HostTransport, RemoteHostClient};

struct Listener {
    events: Vec<WorkspaceEvent>,
    _subscription: Subscription,
}

fn listen(cx: &mut TestAppContext) -> gpui::Entity<Listener> {
    cx.update(|cx| {
        let client = HostClient::global(cx);
        cx.new(move |cx| {
            let subscription = client.subscribe_workspace(cx, |this: &mut Listener, event, _| {
                this.events.push(event.clone());
            });
            Listener {
                events: Vec::new(),
                _subscription: subscription,
            }
        })
    })
}

fn pending(cx: &mut TestAppContext, id: &ThreadId) -> Vec<kg_domain::PendingInteraction> {
    let task = cx.update(|cx| {
        HostClient::global(cx).dispatch(Op::Thread(ThreadOp::Interactions { id: id.clone() }), cx)
    });
    let OpResult::Interactions(list) = cx.foreground_executor().block_test(task).unwrap() else {
        panic!("interactions");
    };
    list
}

#[gpui::test]
fn in_process_client_installs_as_global_and_caches_snapshots(cx: &mut TestAppContext) {
    let _data = crate::tests::kagan::theme_only(cx);
    assert!(cx.update(|cx| cx.has_global::<HostClient>()));
    cx.update(|cx| {
        assert!(HostClient::global(cx).workspace().is_some());
    });
    let first = cx.update(|cx| HostClient::global(cx).snapshot(cx));
    let second = cx.update(|cx| HostClient::global(cx).snapshot(cx));
    let direct = cx.update(|cx| Workspace::global(cx).read(cx).snapshot(cx));
    assert!(Arc::ptr_eq(&first, &second));
    assert!(Arc::ptr_eq(&first, &direct));
}

#[gpui::test]
fn in_process_client_dispatches_ops_and_reads_grids(cx: &mut TestAppContext) {
    let _data = crate::tests::kagan::theme_only(cx);
    let get = cx.update(|cx| {
        HostClient::global(cx).dispatch(
            Op::Preference(PreferenceOp::Get {
                key: prefs::DENSITY.into(),
            }),
            cx,
        )
    });
    let OpResult::Setting(value) = cx.foreground_executor().block_test(get).unwrap() else {
        panic!("setting");
    };
    assert_eq!(value, json!(null));
    let set = cx.update(|cx| {
        HostClient::global(cx).dispatch(
            Op::Preference(PreferenceOp::Set {
                key: prefs::CONFIRM_ARCHIVE.into(),
                value: json!(true),
            }),
            cx,
        )
    });
    let OpResult::Setting(value) = cx.foreground_executor().block_test(set).unwrap() else {
        panic!("setting");
    };
    assert_eq!(value, json!(true));
    let id = ThreadId("thr_missing".into());
    assert!(cx.update(|cx| HostClient::global(cx).grid(&id, None, cx).is_none()));
}

#[gpui::test]
fn in_process_client_answers_standalone_approvals(cx: &mut TestAppContext) {
    let _data = crate::tests::kagan::theme_only(cx);
    let asked = cx.update(|cx| {
        Workspace::ask_for_person(
            None,
            None,
            "Install?".into(),
            Workspace::confirm_options("Install", ConfirmRole::Primary),
            cx,
        )
    });
    let id = cx.update(|cx| {
        let client = HostClient::global(cx);
        let approvals = client.approvals(cx);
        let approval = approvals.first().expect("approval waiting");
        assert!(client.needs_a_person(&approval.id, cx));
        approval.id.clone()
    });
    let answered =
        cx.update(|cx| HostClient::global(cx).answer_standalone(id.clone(), "approve".into(), cx));
    assert!(matches!(
        cx.foreground_executor().block_test(answered).unwrap(),
        OpResult::Done
    ));
    cx.update(|cx| {
        let client = HostClient::global(cx);
        assert!(client.approvals(cx).is_empty());
        assert!(!client.needs_a_person(&id, cx));
    });
    assert_eq!(
        cx.foreground_executor().block_test(asked).unwrap(),
        "approve"
    );
}

fn ask(
    cx: &mut TestAppContext,
    thread: &ThreadId,
    fields: Option<Vec<AskField>>,
) -> Task<Result<OpResult, OpError>> {
    cx.update(|cx| {
        HostClient::global(cx).dispatch(
            Op::Thread(ThreadOp::Ask {
                id: thread.clone(),
                title: "Ship it?".into(),
                options: Workspace::confirm_options("Ship", ConfirmRole::Primary),
                describe: Vec::new(),
                other: false,
                fields,
            }),
            cx,
        )
    })
}

#[gpui::test]
fn in_process_client_answers_thread_questions_with_fields(cx: &mut TestAppContext) {
    let _data = crate::tests::kagan::host_then(cx, |_| {});
    let thread = crate::tests::kagan::run_shell(cx);
    let asked = ask(
        cx,
        &thread,
        Some(vec![AskField::String {
            id: "name".into(),
            label: "Name".into(),
            placeholder: None,
            default: None,
        }]),
    );
    crate::tests::kagan::wait_until(cx, |cx| !pending(cx, &thread).is_empty());
    let interaction = pending(cx, &thread).remove(0).id;
    let fields = BTreeMap::from([("name".to_owned(), json!("Ada"))]);
    let answered = cx.update(|cx| {
        HostClient::global(cx).answer(&thread, interaction, "approve".into(), fields, cx)
    });
    assert!(matches!(
        cx.foreground_executor().block_test(answered).unwrap(),
        OpResult::Done
    ));
    let OpResult::Answered { option, .. } = cx.foreground_executor().block_test(asked).unwrap()
    else {
        panic!("answered");
    };
    assert_eq!(option, "approve");
}

#[gpui::test]
fn in_process_client_cancels_thread_questions(cx: &mut TestAppContext) {
    let _data = crate::tests::kagan::host_then(cx, |_| {});
    let thread = crate::tests::kagan::run_shell(cx);
    let asked = ask(cx, &thread, None);
    crate::tests::kagan::wait_until(cx, |cx| !pending(cx, &thread).is_empty());
    let interaction = pending(cx, &thread).remove(0).id;
    let cancelled =
        cx.update(|cx| HostClient::global(cx).cancel_question(&thread, interaction, cx));
    assert!(matches!(
        cx.foreground_executor().block_test(cancelled).unwrap(),
        OpResult::Done
    ));
    let asked = cx.foreground_executor().block_test(asked).unwrap();
    assert!(matches!(
        asked,
        OpResult::Answered { option, .. } if option == "cancel"
    ));
    assert!(pending(cx, &thread).is_empty());
}

#[gpui::test]
fn in_process_client_delegates_grid_reads(cx: &mut TestAppContext) {
    let _data = crate::tests::kagan::host_then(cx, |_| {});
    let thread = crate::tests::kagan::run_shell(cx);
    let program = cx.update(|cx| HostClient::global(cx).grid(&thread, None, cx));
    let direct = cx.update(|cx| Workspace::global(cx).read(cx).grid(&thread, None));
    assert!(Arc::ptr_eq(
        program.as_ref().expect("program grid"),
        direct.as_ref().expect("workspace grid")
    ));
    assert!(
        cx.update(|cx| HostClient::global(cx).grid(&thread, Some(0), cx))
            .is_none()
    );
    let missing = ThreadId("thr_missing".into());
    assert!(
        cx.update(|cx| HostClient::global(cx).grid(&missing, None, cx))
            .is_none()
    );
}

#[gpui::test]
async fn in_process_client_receives_bus_events(cx: &mut TestAppContext) {
    let _data = crate::tests::kagan::theme_only(cx);
    let mut events = cx.update(|cx| HostClient::global(cx).subscribe_events(cx));
    let set = cx.update(|cx| {
        HostClient::global(cx).dispatch(
            Op::Preference(PreferenceOp::Set {
                key: prefs::CONFIRM_ARCHIVE.into(),
                value: json!(false),
            }),
            cx,
        )
    });
    cx.foreground_executor().block_test(set).unwrap();
    let CoreEventItem::Event(event) = events.recv().await else {
        panic!("expected a core event");
    };
    assert!(matches!(event.as_ref(), CoreEvent::WorkspaceChanged { .. }));
}

#[gpui::test]
fn in_process_client_reads_records_by_id(cx: &mut TestAppContext) {
    let _data = crate::tests::kagan::host_then(cx, |_| {});
    let thread = crate::tests::kagan::run_shell(cx);
    let (record, project, environment) = cx.update(|cx| {
        let client = HostClient::global(cx);
        let record = client.thread(&thread, cx).expect("thread");
        let project = client.project(&record.project_id, cx).expect("project");
        let environment = client
            .environment(record.environment_id.as_ref().expect("environment id"), cx)
            .expect("environment");
        (record, project, environment)
    });
    assert_eq!(record.id, thread);
    assert_eq!(project.id, record.project_id);
    assert_eq!(environment.project_id, record.project_id);
    cx.update(|cx| {
        let client = HostClient::global(cx);
        assert!(client.thread_state(&thread, cx).is_some());
        assert!(client.sidebar(cx).threads.iter().any(|t| t.id == thread));
        assert!(client.queued(&thread, cx).is_empty());
        assert_eq!(client.forks(&thread, cx), kg_domain::Forks::None);
        assert!(!client.recovery(&thread, cx));
        assert!(client.end_line(&thread, cx).is_none());
        assert!(client.stopped_line(&thread, cx).is_none());
        assert!(client.clock_now(cx).0 > 0);
        let missing = ThreadId("thr_missing".into());
        assert!(client.thread(&missing, cx).is_none());
        let missing = ProjectId("prj_missing".into());
        assert!(client.project(&missing, cx).is_none());
        assert!(client.saved_icon_for_line("missing", cx).is_none());
    });
}

#[gpui::test]
fn subscribe_workspace_resyncs_after_lagged_core_events(cx: &mut TestAppContext) {
    let _data = crate::tests::kagan::theme_only(cx);
    cx.executor().allow_parking();
    let bus = CoreEventBus::new(1);
    let subscription = bus.subscribe();
    let client = cx.update(|cx| {
        let events = cx.new(|cx| HostEvents::remote(subscription, cx));
        HostClient {
            transport: HostTransport::InProcess(Workspace::global(cx).handle()),
            events,
        }
    });
    let listener = cx.update(|cx| {
        let client = client.clone();
        cx.new(move |cx| {
            let subscription = client.subscribe_workspace(cx, |this: &mut Listener, event, _| {
                this.events.push(event.clone());
            });
            Listener {
                events: Vec::new(),
                _subscription: subscription,
            }
        })
    });
    let thread = ThreadId("thr_lagged".into());
    assert!(bus.publish(CoreEvent::ScreenDirty {
        thread_id: thread.clone(),
        extra: None,
    }));
    assert!(bus.publish(CoreEvent::ScreenDirty {
        thread_id: thread.clone(),
        extra: Some(1),
    }));
    drop(bus);
    cx.run_until_parked();
    cx.update(|cx| {
        let events = &listener.read(cx).events;
        assert_eq!(events.len(), 2, "{events:?}");
        assert!(matches!(events[0], WorkspaceEvent::Changed), "{events:?}");
        assert!(
            matches!(&events[1], WorkspaceEvent::Screen(seen, Some(1)) if seen == &thread),
            "{events:?}"
        );
    });
}

#[gpui::test]
fn in_process_window_keeps_events_without_dropping_and_merges_screens(cx: &mut TestAppContext) {
    let _data = crate::tests::kagan::theme_only(cx);
    let listener = listen(cx);
    let thread = ThreadId("thr_lossless".into());
    cx.update(|cx| {
        Workspace::global(cx).update(cx, |_, cx| {
            cx.emit(WorkspaceEvent::Notice(
                thread.clone(),
                kg_domain::NotifyReason::Asked,
            ));
            for _ in 0..300 {
                cx.emit(WorkspaceEvent::Screen(thread.clone(), None));
            }
            cx.emit(WorkspaceEvent::Queue(thread.clone()));
        });
    });
    cx.run_until_parked();
    cx.update(|cx| {
        let events = &listener.read(cx).events;
        let relevant: Vec<_> = events
            .iter()
            .filter(|event| match event {
                WorkspaceEvent::Notice(id, _)
                | WorkspaceEvent::Screen(id, _)
                | WorkspaceEvent::Queue(id) => id == &thread,
                _ => false,
            })
            .collect();
        assert!(
            relevant
                .iter()
                .any(|event| matches!(event, WorkspaceEvent::Notice(..))),
            "the notice was lost: {relevant:?}"
        );
        assert!(
            relevant
                .iter()
                .any(|event| matches!(event, WorkspaceEvent::Queue(..))),
            "the queue event was lost: {relevant:?}"
        );
        let screens = relevant
            .iter()
            .filter(|event| matches!(event, WorkspaceEvent::Screen(..)))
            .count();
        assert_eq!(screens, 1, "repeated screens are merged: {relevant:?}");
        assert!(
            matches!(relevant.first(), Some(WorkspaceEvent::Notice(..)))
                && matches!(relevant.last(), Some(WorkspaceEvent::Queue(..))),
            "events arrived out of order: {relevant:?}"
        );
    });
}

#[gpui::test]
fn in_process_window_sees_earlier_events_before_an_operation_result(cx: &mut TestAppContext) {
    let _data = crate::tests::kagan::theme_only(cx);
    let listener = listen(cx);
    let set = cx.update(|cx| {
        HostClient::global(cx).dispatch(
            Op::Preference(PreferenceOp::Set {
                key: prefs::CONFIRM_ARCHIVE.into(),
                value: json!(true),
            }),
            cx,
        )
    });
    assert!(matches!(
        cx.foreground_executor().block_test(set).unwrap(),
        OpResult::Setting(serde_json::Value::Bool(true))
    ));
    cx.update(|cx| {
        let events = &listener.read(cx).events;
        assert!(
            events
                .iter()
                .any(|event| matches!(event, WorkspaceEvent::Changed)),
            "the result arrived before the change event: {events:?}"
        );
    });
}

#[gpui::test]
fn replacing_in_process_host_client_releases_previous_events_bridge(cx: &mut TestAppContext) {
    let _data = crate::tests::kagan::theme_only(cx);
    let (old, weak) = cx.update(|cx| {
        let old = HostClient::global(cx);
        let weak = old.events.downgrade();
        (old, weak)
    });
    cx.update(|cx| HostClient::install_in_process(cx, Workspace::global(cx).handle()));
    drop(old);
    assert!(weak.upgrade().is_none());
}

#[gpui::test]
fn replacing_remote_host_client_releases_previous_events_bridge(cx: &mut TestAppContext) {
    let _data = crate::tests::kagan::theme_only(cx);
    cx.executor().allow_parking();
    let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
    let (addr, server) = spawn_server(None, move |_, _| {
        let _ = done_rx.recv();
    });
    let remote = RemoteHostClient::connect(loopback(addr, None)).unwrap();
    cx.update(|cx| HostClient::install_remote(remote, cx));
    let (old, weak) = cx.update(|cx| {
        let old = HostClient::global(cx);
        let weak = old.events.downgrade();
        (old, weak)
    });
    cx.update(|cx| HostClient::install_in_process(cx, Workspace::global(cx).handle()));
    drop(old);
    assert!(weak.upgrade().is_none());
    done_tx.send(()).unwrap();
    server.join().unwrap();
}

#[gpui::test]
fn remote_client_falls_back_for_host_only_seams(cx: &mut TestAppContext) {
    let _data = crate::tests::kagan::theme_only(cx);
    cx.executor().allow_parking();
    let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
    let (addr, server) = spawn_server(None, move |mut stream, mut reader| {
        loop {
            let frame: ClientFrame = read_frame(&mut reader);
            match frame {
                ClientFrame::Grid { id, .. } => {
                    write_frame(&mut stream, &HostFrame::Grid { id, grid: None });
                }
                ClientFrame::ApproveSetup {
                    id,
                    project_id,
                    hash,
                    run,
                    receipt,
                } => {
                    assert_eq!(project_id, ProjectId("prj_missing".into()));
                    assert_eq!(hash, "hash");
                    assert!(run);
                    assert!(receipt.is_none());
                    write_frame(
                        &mut stream,
                        &HostFrame::Reply {
                            id,
                            result: FrameResult::Ok(Box::new(OpResult::Done)),
                        },
                    );
                    break;
                }
                other => panic!("expected grid or approve setup, got {other:?}"),
            }
        }
        let _ = done_rx.recv();
    });
    let remote = RemoteHostClient::connect(loopback(addr, None)).unwrap();
    cx.update(|cx| HostClient::install_remote(remote, cx));
    let (approve, stop) = cx.update(|cx| {
        let client = HostClient::global(cx);
        let missing_thread = ThreadId("thr_missing".into());
        assert!(client.workspace().is_none());
        assert!(client.data_dir(cx).is_none());
        assert!(client.keymap_error(cx).is_none());
        assert!(client.approvals(cx).is_empty());
        assert!(client.grid(&missing_thread, None, cx).is_none());
        assert!(client.extras(&missing_thread, cx).is_none());
        assert!(client.freeing_space(cx).is_none());
        assert!(matches!(client.reload_keymap(cx), Err(OpError::Invalid(_))));
        let driver: kg_core::UiDispatch =
            Arc::new(|_| Box::pin(std::future::ready(Ok(OpResult::Done))));
        assert!(matches!(
            client.set_ui_driver(driver, cx),
            Err(OpError::Invalid(_))
        ));
        assert!(!client.recovery(&missing_thread, cx));
        assert!(client.end_line(&missing_thread, cx).is_none());
        assert!(client.stopped_line(&missing_thread, cx).is_none());
        assert!(client.saved_icon_for_line("missing", cx).is_none());
        assert_eq!(client.sidebar(cx).threads.len(), 0);
        let stop = client.stop_for_quit(cx);
        (
            client.approve_setup(ProjectId("prj_missing".into()), "hash", true, cx),
            stop,
        )
    });
    cx.foreground_executor()
        .block_test(approve)
        .expect("remote approve_setup");
    let error = cx
        .foreground_executor()
        .block_test(stop)
        .expect_err("remote stop_for_quit");
    assert!(matches!(error, OpError::Invalid(_)));
    done_tx.send(()).unwrap();
    server.join().unwrap();
}

#[test]
fn core_events_map_to_workspace_events() {
    let project = ProjectId("prj_test".into());
    let thread = ThreadId("thr_test".into());
    assert!(matches!(
        workspace_event(&CoreEvent::WorkspaceChanged { generation: 3 }),
        kg_core::WorkspaceEvent::Changed
    ));
    assert!(matches!(
        workspace_event(&CoreEvent::ScreenDirty {
            thread_id: thread.clone(),
            extra: Some(2),
        }),
        kg_core::WorkspaceEvent::Screen(seen, Some(2)) if seen == thread
    ));
    let event = Event {
        thread_id: thread.clone(),
        seq: 1,
        at: Timestamp(1),
        kind: EventKind::Stopped,
    };
    assert!(matches!(
        workspace_event(&CoreEvent::ThreadEvent {
            project_id: project.clone(),
            event: Box::new(event.clone()),
        }),
        kg_core::WorkspaceEvent::Event {
            project_id: seen_project,
            event: seen,
        } if seen_project == project && *seen == event
    ));
}
