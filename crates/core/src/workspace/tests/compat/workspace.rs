use std::pin::Pin;

use kg_domain::{
    ApprovalDetail, InteractionOption, Op, OpError, OpResult, PendingInteractionId, ProjectId,
    ThreadId,
};

use crate::host::database::Result;
use crate::runtime::RuntimeTask;
use crate::workspace::Workspace;

use super::{TestWorkspace, WeakTestWorkspace, current, pump_events, pumped};

impl Workspace {
    /// # Panics
    ///
    /// Panics when no workspace is open.
    #[must_use]
    pub fn global<C: ?Sized>(_cx: &C) -> TestWorkspace {
        match current() {
            Some(workspace) => workspace,
            None => panic!("a workspace global is open"),
        }
    }

    #[must_use]
    pub fn try_global<C: ?Sized>(_cx: &C) -> Option<TestWorkspace> {
        current()
    }

    pub fn dispatch<C: ?Sized>(op: Op, _cx: &mut C) -> RuntimeTask<Result<OpResult>> {
        let workspace = current();
        match workspace {
            Some(workspace) => pumped(workspace.handle().dispatch(op)),
            None => RuntimeTask::ready(Err(OpError::Failed("workspace is not open".into()))),
        }
    }

    pub fn wake_shown<C: ?Sized>(id: &ThreadId, _cx: &mut C) -> RuntimeTask<Result<()>> {
        let workspace = current();
        match workspace {
            Some(workspace) => pumped(workspace.handle().wake_shown(id)),
            None => RuntimeTask::ready(Err(OpError::Failed("workspace is not open".into()))),
        }
    }

    pub fn dispatch_with_origin<C: ?Sized>(
        op: Op,
        origin: kg_domain::MessageOrigin,
        _cx: &mut C,
    ) -> RuntimeTask<Result<OpResult>> {
        let workspace = current();
        match workspace {
            Some(workspace) => pumped(workspace.handle().dispatch_with_origin(op, origin)),
            None => RuntimeTask::ready(Err(OpError::Failed("workspace is not open".into()))),
        }
    }

    pub fn dispatch_for<C: ?Sized>(
        op: Op,
        requester: Option<crate::Requester>,
        _cx: &mut C,
    ) -> RuntimeTask<Result<OpResult>> {
        let workspace = current();
        match workspace {
            Some(workspace) => pumped(workspace.handle().dispatch_for(op, requester)),
            None => RuntimeTask::ready(Err(OpError::Failed("workspace is not open".into()))),
        }
    }

    pub fn rename_once<C: ?Sized>(
        id: ThreadId,
        title: String,
        _cx: &mut C,
    ) -> RuntimeTask<Result<OpResult>> {
        let workspace = current();
        match workspace {
            Some(workspace) => pumped(workspace.handle().rename_once(id, title)),
            None => RuntimeTask::ready(Err(OpError::Failed("workspace is not open".into()))),
        }
    }

    pub fn answer<C: ?Sized>(
        thread_id: &ThreadId,
        interaction_id: PendingInteractionId,
        option_id: String,
        cx: &mut C,
    ) -> RuntimeTask<Result<OpResult>> {
        Self::answer_fields(
            thread_id,
            interaction_id,
            option_id,
            std::collections::BTreeMap::new(),
            cx,
        )
    }

    pub fn answer_fields<C: ?Sized>(
        thread_id: &ThreadId,
        interaction_id: PendingInteractionId,
        option_id: String,
        fields: std::collections::BTreeMap<String, serde_json::Value>,
        _cx: &mut C,
    ) -> RuntimeTask<Result<OpResult>> {
        let workspace = current();
        match workspace {
            Some(workspace) => pumped(workspace.handle().answer_fields(
                thread_id,
                interaction_id,
                option_id,
                fields,
            )),
            None => RuntimeTask::ready(Err(OpError::Failed("workspace is not open".into()))),
        }
    }

    pub fn answer_standalone<C: ?Sized>(
        interaction_id: PendingInteractionId,
        option_id: String,
        _cx: &mut C,
    ) -> RuntimeTask<Result<OpResult>> {
        let workspace = current();
        match workspace {
            Some(workspace) => pumped(
                workspace
                    .handle()
                    .answer_standalone(interaction_id, option_id),
            ),
            None => RuntimeTask::ready(Err(OpError::Failed("workspace is not open".into()))),
        }
    }

    pub fn cancel_question<C: ?Sized>(
        thread_id: &ThreadId,
        interaction_id: PendingInteractionId,
        _cx: &mut C,
    ) -> RuntimeTask<Result<OpResult>> {
        let workspace = current();
        match workspace {
            Some(workspace) => pumped(
                workspace
                    .handle()
                    .cancel_question(thread_id, interaction_id),
            ),
            None => RuntimeTask::ready(Err(OpError::Failed("workspace is not open".into()))),
        }
    }

    #[cfg(any(test, feature = "test"))]
    pub fn ask<C: ?Sized>(
        thread_id: &ThreadId,
        title: String,
        options: Vec<InteractionOption>,
        _cx: &mut C,
    ) -> RuntimeTask<Result<String>> {
        let workspace = current();
        match workspace {
            Some(workspace) => pumped(workspace.handle().ask(thread_id, title, options)),
            None => RuntimeTask::ready(Err(OpError::Failed("workspace is not open".into()))),
        }
    }

    pub fn ask_for_person<C: ?Sized>(
        thread_id: Option<&ThreadId>,
        requester: Option<crate::Requester>,
        title: String,
        options: Vec<InteractionOption>,
        cx: &mut C,
    ) -> RuntimeTask<Result<String>> {
        Self::ask_for_person_detail(thread_id, requester, title, None, options, cx)
    }

    pub fn ask_for_person_detail<C: ?Sized>(
        thread_id: Option<&ThreadId>,
        requester: Option<crate::Requester>,
        title: String,
        detail: Option<ApprovalDetail>,
        options: Vec<InteractionOption>,
        _cx: &mut C,
    ) -> RuntimeTask<Result<String>> {
        let workspace = current();
        match workspace {
            Some(workspace) => pumped(
                workspace
                    .handle()
                    .ask_for_person_detail(thread_id, requester, title, detail, options),
            ),
            None => RuntimeTask::ready(Err(OpError::Failed("workspace is not open".into()))),
        }
    }

    pub fn confirm<C: ?Sized>(
        thread_id: Option<&ThreadId>,
        requester: Option<crate::Requester>,
        question: String,
        detail: Option<ApprovalDetail>,
        verb: &str,
        role: crate::ConfirmRole,
        _cx: &mut C,
    ) -> RuntimeTask<Result<()>> {
        let workspace = current();
        match workspace {
            Some(workspace) => pumped(
                workspace
                    .handle()
                    .confirm(thread_id, requester, question, detail, verb, role),
            ),
            None => RuntimeTask::ready(Err(OpError::Failed("workspace is not open".into()))),
        }
    }

    pub fn stop_for_quit<C: ?Sized>(_cx: &mut C) -> RuntimeTask<Result<()>> {
        let workspace = current();
        match workspace {
            Some(workspace) => pumped(workspace.handle().stop_for_quit()),
            None => RuntimeTask::ready(Err(OpError::Failed("workspace is not open".into()))),
        }
    }

    pub fn approve_setup<C: ?Sized>(
        project_id: ProjectId,
        hash: &str,
        run: bool,
        _cx: &mut C,
    ) -> RuntimeTask<Result<()>> {
        let workspace = current();
        match workspace {
            Some(workspace) => pumped(workspace.handle().approve_setup(project_id, hash, run)),
            None => RuntimeTask::ready(Err(OpError::Failed("workspace is not open".into()))),
        }
    }

    pub fn refresh<C: ?Sized>(
        this: &WeakTestWorkspace,
        _cx: &mut C,
    ) -> Pin<Box<dyn std::future::Future<Output = Result<()>> + Send>> {
        let handle = this.handle();
        Box::pin(async move {
            let handle = handle.ok_or_else(|| crate::common::closed("workspace closed"))?;
            let result = handle.refresh().await;
            pump_events();
            result
        })
    }

    pub fn events<C: ?Sized>(
        this: &WeakTestWorkspace,
        id: ThreadId,
        kinds: Vec<kg_domain::EventKind>,
        _cx: &mut C,
    ) -> Pin<Box<dyn std::future::Future<Output = Result<()>> + Send>> {
        let handle = this.handle();
        Box::pin(async move {
            let handle = handle.ok_or_else(|| crate::common::closed("workspace closed"))?;
            let result = handle.events(id, kinds).await;
            pump_events();
            result
        })
    }

    #[cfg(any(test, feature = "test"))]
    pub fn thread_output<C: ?Sized>(
        id: &ThreadId,
        cap: usize,
        _cx: &mut C,
    ) -> RuntimeTask<Result<String>> {
        let workspace = current();
        match workspace {
            Some(workspace) => pumped(workspace.handle().thread_output(id, cap)),
            None => RuntimeTask::ready(Err(OpError::Failed("workspace is not open".into()))),
        }
    }
}
