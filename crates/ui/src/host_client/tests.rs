use std::collections::BTreeMap;
use std::sync::Arc;

use gpui::{AppContext as _, Subscription, Task, TestAppContext};
use kg_core::{ConfirmRole, Workspace, WorkspaceEvent};
use kg_domain::{
    AskField, Op, OpError, OpResult, PreferenceOp, ProjectId, ThreadId, ThreadOp, prefs,
};
use serde_json::json;

use super::HostClient;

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

#[test]
fn notification_kinds_do_not_collapse_into_turn_ended() {
    let map = |kind: &str| {
        super::events::map_notification(
            ThreadId("thr_1".into()),
            kind,
            "Nightly".into(),
            "paused".into(),
        )
    };
    assert!(matches!(
        map("queue"),
        Some(kg_core::WorkspaceEvent::Queue(id)) if id == ThreadId("thr_1".into())
    ));
    assert!(matches!(
        map("automation_paused"),
        Some(kg_core::WorkspaceEvent::AutomationPaused(name, reason))
            if name == "Nightly" && reason == "paused"
    ));
    assert!(matches!(
        map("turn_ended"),
        Some(kg_core::WorkspaceEvent::Notice(id, kg_domain::NotifyReason::TurnEnded))
            if id == ThreadId("thr_1".into())
    ));
    assert!(map("unknown_future_kind").is_none());
}

#[gpui::test]
fn in_process_client_installs_as_global_and_caches_snapshots(cx: &mut TestAppContext) {
    let _data = crate::tests::kagan::theme_only(cx);
    assert!(cx.update(|cx| cx.has_global::<HostClient>()));
    let first = cx.update(|cx| HostClient::global(cx).snapshot(cx));
    let second = cx.update(|cx| HostClient::global(cx).snapshot(cx));
    let direct = cx.update(|cx| Workspace::global(cx).read(cx).snapshot(cx));
    assert!(Arc::ptr_eq(&first, &second));
    assert_eq!(first.generation, direct.generation);
    assert_eq!(first.projects, direct.projects);
    assert_eq!(first.environments, direct.environments);
    assert_eq!(first.threads, direct.threads);
    assert_eq!(first.sections, direct.sections);
    assert_eq!(first.saved_programs, direct.saved_programs);
}

#[gpui::test]
fn client_trait_uses_the_same_seam_for_snapshot_dispatch_grid_and_subscriptions(
    cx: &mut TestAppContext,
) {
    let _data = crate::tests::kagan::theme_only(cx);
    let client = cx.update(|cx| HostClient::global(cx));
    let trait_snapshot = cx.update(|cx| kg_ui_shared::UiClient::snapshot(&client, cx));
    let direct = cx.update(|cx| client.snapshot(cx));
    assert!(Arc::ptr_eq(&trait_snapshot, &direct));
    assert!(!kg_ui_shared::UiClient::is_remote(&client));
    let missing = ThreadId("thr_missing".into());
    client.watch_thread(&missing);
    client.unwatch_thread(&missing);
    assert!(
        cx.update(|cx| kg_ui_shared::UiClient::grid(&client, &missing, None, cx))
            .is_none()
    );
    let task = cx.update(|cx| {
        kg_ui_shared::UiClient::dispatch(
            &client,
            Op::Preference(PreferenceOp::Get {
                key: prefs::DENSITY.into(),
            }),
            cx,
        )
    });
    let OpResult::Setting(value) = cx.foreground_executor().block_test(task).unwrap() else {
        panic!("setting");
    };
    assert_eq!(value, json!(null));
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
    let answered = cx.update(|cx| {
        let action = crate::kagan::test_person_action();
        HostClient::global(cx).answer_standalone(id.clone(), "approve".into(), action, cx)
    });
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
        let action = crate::kagan::test_person_action();
        HostClient::global(cx).answer(&thread, interaction, "approve".into(), fields, action, cx)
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
    let cancelled = cx.update(|cx| {
        let action = crate::kagan::test_person_action();
        HostClient::global(cx).cancel_question(&thread, interaction, action, cx)
    });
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
