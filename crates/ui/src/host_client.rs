use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use gpui::{App, Entity, Global, Task};
use kg_core::{Approval, CoreEventSubscription, Grid, Workspace, WorkspaceSnapshot};
use kg_domain::{
    Environment, EnvironmentId, MessageOrigin, Op, OpError, OpResult, PendingInteractionId,
    Project, ProjectId, Thread, ThreadId, ThreadIndicator,
};
use kg_protocol::GridSnapshot;
use serde_json::Value;

mod remote;
#[cfg(test)]
mod remote_test;

pub use remote::{RemoteHostClient, RemoteTarget};

#[derive(Clone, Debug)]
pub struct HostClient {
    transport: HostTransport,
}

#[derive(Clone, Debug)]
enum HostTransport {
    InProcess(Entity<Workspace>),
    Remote(RemoteHostClient),
}

impl Global for HostClient {}

impl HostClient {
    pub fn install_in_process(cx: &mut App) {
        let workspace = Workspace::global(cx);
        cx.set_global(Self {
            transport: HostTransport::InProcess(workspace),
        });
    }

    pub fn install_remote(remote: RemoteHostClient, cx: &mut App) {
        cx.set_global(Self {
            transport: HostTransport::Remote(remote),
        });
    }

    #[doc = "# Errors\n\nReturns an error when the remote host cannot be reached or refuses the session."]
    pub fn connect_remote(target: RemoteTarget, cx: &mut App) -> Result<(), OpError> {
        let remote = RemoteHostClient::connect(target)?;
        Self::install_remote(remote, cx);
        Ok(())
    }

    #[must_use]
    pub fn global(cx: &App) -> Self {
        cx.global::<Self>().clone()
    }

    #[must_use]
    pub fn try_global(cx: &App) -> Option<Self> {
        cx.try_global::<Self>().cloned()
    }

    #[must_use]
    pub fn workspace(&self) -> Option<&Entity<Workspace>> {
        match &self.transport {
            HostTransport::InProcess(workspace) => Some(workspace),
            HostTransport::Remote(_) => None,
        }
    }

    #[must_use]
    pub fn snapshot(&self, cx: &App) -> Arc<WorkspaceSnapshot> {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace.read(cx).snapshot(cx),
            HostTransport::Remote(remote) => remote.snapshot(),
        }
    }

    pub fn dispatch(&self, op: Op, cx: &mut App) -> Task<Result<OpResult, OpError>> {
        match &self.transport {
            HostTransport::InProcess(_) => Workspace::dispatch(op, cx),
            HostTransport::Remote(remote) => remote.dispatch(op, cx),
        }
    }

    pub fn dispatch_with_origin(
        &self,
        op: Op,
        origin: MessageOrigin,
        cx: &mut App,
    ) -> Task<Result<OpResult, OpError>> {
        match &self.transport {
            HostTransport::InProcess(_) => Workspace::dispatch_with_origin(op, origin, cx),
            HostTransport::Remote(_) => Task::ready(Err(OpError::Invalid(
                "custom message origins over remote host are not supported yet".into(),
            ))),
        }
    }

    pub fn answer(
        &self,
        thread_id: &ThreadId,
        interaction_id: PendingInteractionId,
        option_id: String,
        fields: BTreeMap<String, Value>,
        cx: &mut App,
    ) -> Task<Result<OpResult, OpError>> {
        match &self.transport {
            HostTransport::InProcess(_) => {
                Workspace::answer_fields(thread_id, interaction_id, option_id, fields, cx)
            }
            HostTransport::Remote(remote) => {
                remote.answer(thread_id, interaction_id, option_id, fields, cx)
            }
        }
    }

    pub fn answer_standalone(
        &self,
        interaction_id: PendingInteractionId,
        option_id: String,
        cx: &mut App,
    ) -> Task<Result<OpResult, OpError>> {
        match &self.transport {
            HostTransport::InProcess(_) => {
                Workspace::answer_standalone(interaction_id, option_id, cx)
            }
            HostTransport::Remote(remote) => {
                remote.answer_standalone(interaction_id, option_id, cx)
            }
        }
    }

    pub fn cancel_question(
        &self,
        thread_id: &ThreadId,
        interaction_id: PendingInteractionId,
        cx: &mut App,
    ) -> Task<Result<OpResult, OpError>> {
        match &self.transport {
            HostTransport::InProcess(_) => {
                Workspace::cancel_question(thread_id, interaction_id, cx)
            }
            HostTransport::Remote(_) => Task::ready(Err(OpError::Invalid(
                "cancelling a question over remote host is not supported yet".into(),
            ))),
        }
    }

    #[must_use]
    pub fn grid(&self, thread_id: &ThreadId, terminal: Option<u32>, cx: &App) -> Option<Arc<Grid>> {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace.read(cx).grid(thread_id, terminal),
            HostTransport::Remote(_) => None,
        }
    }

    pub fn grid_snapshot(
        &self,
        thread_id: &ThreadId,
        cx: &mut App,
    ) -> Task<Result<Option<GridSnapshot>, OpError>> {
        match &self.transport {
            HostTransport::InProcess(workspace) => Task::ready(Ok(workspace
                .read(cx)
                .grid(thread_id, None)
                .map(|grid| GridSnapshot::from(grid.as_ref())))),
            HostTransport::Remote(remote) => remote.grid_snapshot(thread_id, cx),
        }
    }

    #[must_use]
    pub fn subscribe_events(&self, cx: &App) -> CoreEventSubscription {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace.read(cx).subscribe_events(),
            HostTransport::Remote(remote) => remote.subscribe_events(),
        }
    }

    #[must_use]
    pub fn approvals(&self, cx: &App) -> Vec<Approval> {
        match &self.transport {
            HostTransport::InProcess(workspace) => {
                workspace.read(cx).approvals().cloned().collect()
            }
            HostTransport::Remote(_) => Vec::new(),
        }
    }

    #[must_use]
    pub fn needs_a_person(&self, id: &PendingInteractionId, cx: &App) -> bool {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace.read(cx).needs_a_person(id),
            HostTransport::Remote(remote) => remote.needs_a_person(id),
        }
    }

    #[must_use]
    pub fn thread(&self, id: &ThreadId, cx: &App) -> Option<Thread> {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace
                .read(cx)
                .thread(id)
                .map(|thread| thread.read(cx).record().clone()),
            HostTransport::Remote(remote) => remote.thread(id),
        }
    }

    #[must_use]
    pub fn project(&self, id: &ProjectId, cx: &App) -> Option<Project> {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace
                .read(cx)
                .project(id)
                .map(|project| project.read(cx).record().clone()),
            HostTransport::Remote(remote) => remote.project(id),
        }
    }

    #[must_use]
    pub fn environment(&self, id: &EnvironmentId, cx: &App) -> Option<Environment> {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace
                .read(cx)
                .environment(id)
                .map(|environment| environment.read(cx).record().clone()),
            HostTransport::Remote(remote) => remote.environment(id),
        }
    }

    #[must_use]
    pub fn thread_indicator(&self, thread: &Thread, cx: &App) -> ThreadIndicator {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace.read(cx).thread_indicator(thread, cx),
            HostTransport::Remote(remote) => remote.thread_indicator(thread),
        }
    }

    #[must_use]
    pub fn thread_indicators(&self, cx: &App) -> HashMap<ThreadId, ThreadIndicator> {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace.read(cx).thread_indicators(cx),
            HostTransport::Remote(remote) => remote.thread_indicators(),
        }
    }

    #[must_use]
    pub fn saved_icon_for_line(&self, line: &str, cx: &App) -> Option<Arc<[u8]>> {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace.read(cx).saved_icon_for_line(line),
            HostTransport::Remote(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use gpui::{Task, TestAppContext};
    use kg_core::{ConfirmRole, CoreEvent, CoreEventItem, Workspace};
    use kg_domain::{
        AskField, MessageOrigin, Op, OpError, OpResult, PluginId, PreferenceOp, ThreadId, ThreadOp,
        prefs,
    };
    use serde_json::json;

    use super::HostClient;

    fn pending(cx: &mut TestAppContext, id: &ThreadId) -> Vec<kg_domain::PendingInteraction> {
        let task = cx.update(|cx| {
            HostClient::global(cx)
                .dispatch(Op::Thread(ThreadOp::Interactions { id: id.clone() }), cx)
        });
        let OpResult::Interactions(list) = cx.foreground_executor().block_test(task).unwrap()
        else {
            panic!("interactions");
        };
        list
    }

    #[gpui::test]
    fn in_process_client_installs_as_global_and_caches_snapshots(cx: &mut TestAppContext) {
        let _data = crate::tests::kagan::theme_only(cx);
        assert!(cx.update(|cx| cx.has_global::<HostClient>()));
        cx.update(|cx| {
            assert_eq!(
                HostClient::global(cx).workspace().cloned(),
                Some(Workspace::global(cx))
            );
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
        let origin = MessageOrigin::Plugin {
            plugin_id: PluginId("dev.test.plugin".into()),
            user_gesture: true,
        };
        let get = cx.update(|cx| {
            HostClient::global(cx).dispatch_with_origin(
                Op::Preference(PreferenceOp::Get {
                    key: prefs::CONFIRM_ARCHIVE.into(),
                }),
                origin,
                cx,
            )
        });
        let OpResult::Setting(value) = cx.foreground_executor().block_test(get).unwrap() else {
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
            HostClient::global(cx).answer_standalone(id.clone(), "approve".into(), cx)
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
            let missing = kg_domain::ThreadId("thr_missing".into());
            assert!(client.thread(&missing, cx).is_none());
            let missing = kg_domain::ProjectId("prj_missing".into());
            assert!(client.project(&missing, cx).is_none());
            assert!(client.saved_icon_for_line("missing", cx).is_none());
        });
    }
}
