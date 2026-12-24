use std::collections::BTreeMap;
use std::path::PathBuf;

use gpui::TestAppContext;
use kg_domain::{
    AutomationId, AutomationOp, EnvOp, EnvironmentSpec, Link, Op, OpError, OptionChoice,
    PendingInteractionId, PluginId, PluginOp, PluginPreviewOp, PreferenceOp, ProgramOp, ProjectId,
    ProjectOp, SavedPromptId, SavedPromptOp, Slot, SlotChoice, ThreadId, ThreadOp, TimeFlags,
    UI_PERSON_ONLY, UpdateTarget,
};
use serde_json::json;

use super::open;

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
        Op::Preference(PreferenceOp::Set {
            key: "slot.chat".into(),
            value: json!("kagan"),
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
        Op::Plugin(PluginOp::Preview {
            op: PluginPreviewOp::Start {
                path: PathBuf::from("missing"),
                thread_id: None,
                interactive_approvals: false,
            },
        }),
        Op::Plugin(PluginOp::Use {
            slot: Slot::Chat,
            id: SlotChoice::Plugin(PluginId("dev.missing".into())),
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
    assert!(
        crate::synthetic::take_person_blocked(),
        "{what}: not marked"
    );
}

#[gpui::test]
fn synthetic_input_refuses_every_person_only_op(cx: &mut TestAppContext) {
    let (_kagan, _window, _data) = open(cx);
    for op in person_only_ops() {
        assert!(
            kg_core::asks_person(&op),
            "asks_person missed a person-only op: {op:?}"
        );
        let task = cx.update(|cx| {
            let _armed = crate::synthetic::arm();
            crate::HostClient::global(cx).dispatch(op.clone(), cx)
        });
        refused(cx, task, &format!("{op:?}"));
    }
}

#[gpui::test]
fn synthetic_input_refuses_person_only_client_methods(cx: &mut TestAppContext) {
    let (_kagan, _window, _data) = open(cx);
    let project = ProjectId("prj_missing".into());
    let thread = ThreadId("thr_missing".into());
    let interaction = PendingInteractionId("int_missing".into());

    let setup = cx.update(|cx| {
        let _armed = crate::synthetic::arm();
        crate::HostClient::global(cx).approve_setup(project, "hash", true, cx)
    });
    refused(cx, setup, "approve_setup");

    let answer = cx.update(|cx| {
        let _armed = crate::synthetic::arm();
        crate::HostClient::global(cx).answer(
            &thread,
            interaction.clone(),
            "approve".into(),
            BTreeMap::new(),
            cx,
        )
    });
    refused(cx, answer, "answer");

    let standalone = cx.update(|cx| {
        let _armed = crate::synthetic::arm();
        crate::HostClient::global(cx).answer_standalone(interaction.clone(), "approve".into(), cx)
    });
    refused(cx, standalone, "answer_standalone");

    let cancelled = cx.update(|cx| {
        let _armed = crate::synthetic::arm();
        crate::HostClient::global(cx).cancel_question(&thread, interaction, cx)
    });
    refused(cx, cancelled, "cancel_question");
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
        Op::Plugin(PluginOp::Use {
            slot: Slot::Chat,
            id: SlotChoice::Kagan,
            thread_id: None,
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
        let _armed = crate::synthetic::arm();
        crate::HostClient::global(cx).dispatch(Op::Env(EnvOp::List { project_id: None }), cx)
    });
    let result = cx.foreground_executor().block_test(task);
    assert!(result.is_ok(), "{result:?}");
    assert!(!crate::synthetic::take_person_blocked());
}
