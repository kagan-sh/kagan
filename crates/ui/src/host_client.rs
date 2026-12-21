use std::collections::BTreeMap;
use std::sync::Arc;

use gpui::{App, Entity, Global, Task};
use kg_core::{CoreEventSubscription, Grid, Workspace, WorkspaceSnapshot};
use kg_domain::{MessageOrigin, Op, OpError, OpResult, PendingInteractionId, ThreadId};
use serde_json::Value;

#[derive(Clone, Debug)]
pub struct HostClient {
    backend: HostBackend,
}

#[derive(Clone, Debug)]
enum HostBackend {
    InProcess(Entity<Workspace>),
}

impl Global for HostClient {}

impl HostClient {
    pub fn install_in_process(cx: &mut App) {
        let workspace = Workspace::global(cx);
        cx.set_global(Self {
            backend: HostBackend::InProcess(workspace),
        });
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
        match &self.backend {
            HostBackend::InProcess(workspace) => Some(workspace),
        }
    }

    #[must_use]
    pub fn snapshot(&self, cx: &App) -> Arc<WorkspaceSnapshot> {
        match &self.backend {
            HostBackend::InProcess(workspace) => workspace.read(cx).snapshot(cx),
        }
    }

    pub fn dispatch(&self, op: Op, cx: &mut App) -> Task<Result<OpResult, OpError>> {
        match &self.backend {
            HostBackend::InProcess(_) => Workspace::dispatch(op, cx),
        }
    }

    pub fn dispatch_with_origin(
        &self,
        op: Op,
        origin: MessageOrigin,
        cx: &mut App,
    ) -> Task<Result<OpResult, OpError>> {
        match &self.backend {
            HostBackend::InProcess(_) => Workspace::dispatch_with_origin(op, origin, cx),
        }
    }

    pub fn answer(
        &self,
        thread_id: ThreadId,
        interaction_id: PendingInteractionId,
        option_id: String,
        fields: BTreeMap<String, Value>,
        cx: &mut App,
    ) -> Task<Result<OpResult, OpError>> {
        match &self.backend {
            HostBackend::InProcess(_) => {
                let answer =
                    Workspace::answer_fields(&thread_id, interaction_id, option_id, fields, cx);
                drop(thread_id);
                answer
            }
        }
    }

    pub fn answer_standalone(
        &self,
        interaction_id: PendingInteractionId,
        option_id: String,
        cx: &mut App,
    ) -> Task<Result<OpResult, OpError>> {
        match &self.backend {
            HostBackend::InProcess(_) => {
                Workspace::answer_standalone(interaction_id, option_id, cx)
            }
        }
    }

    #[must_use]
    pub fn grid(&self, thread_id: &ThreadId, cx: &App) -> Option<Arc<Grid>> {
        match &self.backend {
            HostBackend::InProcess(workspace) => workspace.read(cx).grid(thread_id, None),
        }
    }

    #[must_use]
    pub fn subscribe_events(&self, cx: &App) -> CoreEventSubscription {
        match &self.backend {
            HostBackend::InProcess(workspace) => workspace.read(cx).subscribe_events(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use gpui::TestAppContext;
    use kg_core::{CoreEvent, CoreEventItem, Workspace};
    use kg_domain::{MessageOrigin, Op, OpResult, PluginId, PreferenceOp, prefs};
    use serde_json::json;

    use super::HostClient;

    fn installed(cx: &mut TestAppContext) -> tempfile::TempDir {
        let data = crate::tests::kagan::theme_only(cx);
        cx.update(HostClient::install_in_process);
        data
    }

    #[gpui::test]
    fn in_process_client_installs_as_global_and_caches_snapshots(cx: &mut TestAppContext) {
        let _data = crate::tests::kagan::theme_only(cx);
        assert!(cx.update(|cx| HostClient::try_global(cx).is_none()));
        cx.update(HostClient::install_in_process);
        assert!(cx.update(|cx| HostClient::try_global(cx).is_some()));
        assert!(cx.update(|cx| HostClient::global(cx).workspace().is_some()));
        let first = cx.update(|cx| HostClient::global(cx).snapshot(cx));
        let second = cx.update(|cx| HostClient::global(cx).snapshot(cx));
        let direct = cx.update(|cx| Workspace::global(cx).read(cx).snapshot(cx));
        assert!(Arc::ptr_eq(&first, &second));
        assert!(Arc::ptr_eq(&first, &direct));
    }

    #[gpui::test]
    fn in_process_client_dispatches_ops_and_reads_grids(cx: &mut TestAppContext) {
        let _data = installed(cx);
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
        let id = kg_domain::ThreadId("thr_missing".into());
        assert!(cx.update(|cx| HostClient::global(cx).grid(&id, cx).is_none()));
    }

    #[gpui::test]
    async fn in_process_client_receives_bus_events(cx: &mut TestAppContext) {
        let _data = installed(cx);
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
}
