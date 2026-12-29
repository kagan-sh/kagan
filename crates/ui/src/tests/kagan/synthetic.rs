use std::path::PathBuf;

use gpui::{AppContext as _, TestAppContext};
use kg_domain::{
    AutomationId, AutomationOp, EnvOp, EnvironmentSpec, Link, Op, OpError, OptionChoice, PluginId,
    PluginOp, PreferenceOp, ProgramOp, ProjectId, ProjectOp, SavedPromptId, SavedPromptOp,
    ThreadId, ThreadOp, TimeFlags, UI_PERSON_ONLY, UpdateTarget,
};
use serde_json::json;

use kg_core::Workspace;

use super::{approval_answer, ask_delete_plugin, click, open, ui};

fn risky_choice() -> OptionChoice {
    OptionChoice {
        id: "mode".into(),
        value: "bypassPermissions".into(),
    }
}

fn core_person_only_ops() -> Vec<Op> {
    let thread = ThreadId("thr_missing".into());
    let project = ProjectId("prj_missing".into());
    let mut run = crate::tests::kagan::terminal_run(ProjectId::personal(), "shell");
    run.options = vec![risky_choice()];
    vec![
        Op::Project(ProjectOp::Remove {
            id: project.clone(),
        }),
        Op::Program(ProgramOp::Remove {
            name: "missing".into(),
        }),
        Op::Env(EnvOp::Set {
            name: "TEST_KAGAN".into(),
            project_id: None,
            value: Some("1".into()),
            thread_id: None,
        }),
        Op::Env(EnvOp::Remove {
            name: "TEST_KAGAN".into(),
            project_id: None,
            thread_id: None,
        }),
        Op::SavedPrompt(SavedPromptOp::Delete {
            id: SavedPromptId("svp_missing".into()),
        }),
        Op::Thread(ThreadOp::Delete {
            id: thread.clone(),
            approval_thread_id: None,
        }),
        Op::Thread(ThreadOp::DeleteArchived),
        Op::Thread(ThreadOp::DeleteArchivedMany { ids: Vec::new() }),
        Op::Thread(ThreadOp::EditSent {
            id: thread.clone(),
            seq: 1,
            text: "changed".into(),
        }),
        Op::Thread(ThreadOp::Option {
            id: thread.clone(),
            option: "mode".into(),
            value: "bypassPermissions".into(),
        }),
        Op::Thread(ThreadOp::Run(Box::new(run))),
        Op::Automation(AutomationOp::Add {
            name: "Missing".into(),
            body: "ping".into(),
            project_id: project.clone(),
            program: "claude".into(),
            time: TimeFlags {
                in_minutes: Some(60),
                ..TimeFlags::default()
            },
            environment: EnvironmentSpec::Personal,
            link: Link::Terminal,
            options: vec![risky_choice()],
        }),
        Op::Automation(AutomationOp::Update {
            id: AutomationId("auto_missing".into()),
            name: None,
            text: None,
            program: None,
            time: TimeFlags::default(),
            environment: None,
            link: None,
            options: Some(vec![risky_choice()]),
        }),
        Op::Automation(AutomationOp::Delete {
            id: AutomationId("auto_missing".into()),
            confirmed: true,
        }),
    ]
}

fn plugin_person_only_ops() -> Vec<Op> {
    vec![
        Op::Plugin(PluginOp::Install {
            source: "missing".into(),
            plugin: None,
            thread_id: None,
        }),
        Op::Plugin(PluginOp::Remove {
            id: PluginId("dev.missing".into()),
            thread_id: None,
        }),
    ]
}

fn person_only_ops() -> Vec<Op> {
    core_person_only_ops()
        .into_iter()
        .chain(plugin_person_only_ops())
        .collect()
}

fn refused<T: std::fmt::Debug + 'static>(
    cx: &mut TestAppContext,
    task: gpui::Task<Result<T, OpError>>,
    what: &str,
) {
    let result = cx.foreground_executor().block_test(task);
    assert!(
        matches!(result, Err(OpError::Invalid(ref message)) if message == UI_PERSON_ONLY),
        "{what}: {result:?}"
    );
}

#[gpui::test]
fn person_only_ops_are_refused_without_a_person_action(cx: &mut TestAppContext) {
    let (_kagan, _window, _data) = open(cx);
    for op in person_only_ops() {
        assert!(
            kg_core::asks_person(&op),
            "asks_person missed a person-only op: {op:?}"
        );
        let task = cx.update(|cx| crate::HostClient::global(cx).dispatch(op.clone(), cx));
        refused(cx, task, &format!("{op:?}"));
    }
}

#[gpui::test]
fn synthetic_input_refuses_person_only_ops_and_marks_the_dispatch(cx: &mut TestAppContext) {
    let (_kagan, _window, _data) = open(cx);
    for op in person_only_ops() {
        let task = cx.update(|cx| {
            let _synthetic = crate::synthetic::synthetic_input();
            crate::kagan::dispatch::send(op.clone(), cx)
        });
        refused(cx, task, &format!("{op:?}"));
        assert!(
            crate::synthetic::take_person_blocked(),
            "{op:?}: not marked"
        );
    }
}

#[gpui::test]
fn synthetic_ui_op_cannot_launder_a_person_action_through_spawn_or_next_frame(
    cx: &mut TestAppContext,
) {
    let (_kagan, window, _data) = open(cx);
    let asked = ask_delete_plugin(cx);
    cx.run_until_parked();
    let button = approval_answer(cx);
    let clicked = ui(
        cx,
        kg_domain::UiOp::Click {
            element_id: button.clone(),
            within: None,
            window: 0,
        },
    );
    refused(cx, gpui::Task::ready(clicked), "approval card click");
    assert_eq!(
        cx.update(|cx| Workspace::global(cx).read(cx).approvals().count()),
        1
    );

    let op = Op::Thread(ThreadOp::DeleteArchived);
    let spawned = cx.update(|cx| {
        let _synthetic = crate::synthetic::synthetic_input();
        crate::kagan::spawn_deferred_person_op(cx, op.clone())
    });
    refused(cx, spawned, "spawned deferred person op");
    let next_frame = cx.update(|cx| {
        let _synthetic = crate::synthetic::synthetic_input();
        cx.update_window(window, |_, window, _| {
            crate::kagan::next_frame_person_op(window, op.clone())
        })
        .unwrap()
    });
    cx.update_window(window, |_, window, cx| {
        window.simulate_next_frame(cx);
    })
    .unwrap();
    let result = cx.foreground_executor().block_test(next_frame.recv());
    assert!(
        matches!(
            result,
            Ok(Err(OpError::Invalid(ref message))) if message == UI_PERSON_ONLY
        ),
        "next frame: {result:?}"
    );
    cx.run_until_parked();
    let still_waiting = cx.update(|cx| Workspace::global(cx).read(cx).approvals().count());
    assert_eq!(still_waiting, 1);
    click(cx, window, &button);
    assert_eq!(cx.foreground_executor().block_test(asked).unwrap(), "yes");
}

#[gpui::test]
fn synthetic_input_still_runs_operations_that_ask_nothing(cx: &mut TestAppContext) {
    let (_kagan, _window, _data) = open(cx);
    let allowed = [
        Op::Env(EnvOp::List { project_id: None }),
        Op::Preference(PreferenceOp::Set {
            key: "notify".into(),
            value: json!("asks"),
        }),
        Op::Thread(ThreadOp::Option {
            id: ThreadId("thr_missing".into()),
            option: "model".into(),
            value: "opus".into(),
        }),
        Op::Plugin(PluginOp::Reload {
            id: PluginId("dev.missing".into()),
            thread_id: None,
        }),
        Op::Plugin(PluginOp::Dev {
            path: PathBuf::from("missing"),
            thread_id: None,
        }),
        Op::Plugin(PluginOp::Update {
            target: UpdateTarget::One(PluginId("dev.missing".into())),
            thread_id: None,
        }),
    ];
    for op in allowed {
        assert!(!kg_core::asks_person(&op), "over-refused {op:?}");
    }
    let task = cx.update(|cx| {
        let _synthetic = crate::synthetic::synthetic_input();
        crate::kagan::dispatch::send(Op::Env(EnvOp::List { project_id: None }), cx)
    });
    let result = cx.foreground_executor().block_test(task);
    assert!(result.is_ok(), "{result:?}");
    assert!(!crate::synthetic::take_person_blocked());
}
