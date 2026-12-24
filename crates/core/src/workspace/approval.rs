use kg_domain::{ApprovalDetail, InteractionOption, OpError, OpResult, PendingInteractionId};

use super::waiting::{Approval, Requester, Waiting, WaitingKind, await_reply};
use super::{Reply, Request};
use crate::{Workspace, WorkspaceEvent};

impl Workspace {
    pub fn approvals(&self) -> impl Iterator<Item = &Approval> {
        self.pending
            .values()
            .filter_map(|waiting| match &waiting.kind {
                WaitingKind::Standalone(approval) => Some(approval),
                WaitingKind::Thread(_) => None,
            })
    }

    // The question's id and its answer: the id is there before the answer, so the caller can keep
    // it while the question waits.
    pub(crate) fn standalone(
        title: String,
        detail: Option<ApprovalDetail>,
        options: Vec<InteractionOption>,
        requester: Option<Requester>,
        cx: &mut gpui::App,
    ) -> (PendingInteractionId, gpui::Task<Result<String, OpError>>) {
        let id = PendingInteractionId(crate::common::id("approval"));
        if requester.as_ref().is_some_and(Requester::is_gone) {
            return (id, gpui::Task::ready(Err(Requester::stopped())));
        }
        let workspace = Self::global(cx);
        let (answer, answered) = async_channel::bounded(1);
        workspace.update(cx, |workspace, cx| {
            workspace.pending.insert(
                id.clone(),
                Waiting {
                    kind: WaitingKind::Standalone(Approval {
                        id: id.clone(),
                        title,
                        detail,
                        options,
                    }),
                    answer,
                    for_a_person: true,
                },
            );
            cx.emit(WorkspaceEvent::Open);
            cx.emit(WorkspaceEvent::Changed);
            cx.notify();
        });
        let workspace = workspace.downgrade();
        let asked_id = id.clone();
        let answer = cx.spawn(async move |cx| {
            let reply = await_reply(requester.as_ref(), answered, || async {
                // The workspace is gone, so there is nothing left to withdraw from.
                let _ = workspace.update(cx, |workspace, cx| {
                    workspace.pending.remove(&asked_id);
                    cx.emit(WorkspaceEvent::Changed);
                    cx.notify();
                });
                Ok(())
            })
            .await?;
            reply
                .map(|reply| reply.option)
                .map_err(|_| OpError::Failed("the approval was cancelled".into()))
        });
        (id, answer)
    }

    /// Answers a standalone approval from native UI only; no operation exposes this method.
    pub fn answer_standalone(
        interaction_id: PendingInteractionId,
        option_id: String,
        cx: &mut gpui::App,
    ) -> gpui::Task<Result<OpResult, OpError>> {
        let workspace = Self::global(cx);
        let submitted = workspace.read(cx).submit(Request::AnswerStandalone {
            interaction_id,
            option_id,
        });
        cx.spawn(async move |_| submitted.await)
    }

    pub(crate) fn answer_approval(
        &mut self,
        id: &PendingInteractionId,
        option: String,
        cx: &mut gpui::Context<Self>,
    ) -> Result<OpResult, OpError> {
        let approval = self
            .pending
            .get(id)
            .and_then(|waiting| match &waiting.kind {
                WaitingKind::Standalone(approval) => Some(approval),
                WaitingKind::Thread(_) => None,
            })
            .ok_or_else(|| OpError::NotFound("this request was already answered".into()))?;
        if !approval.options.iter().any(|choice| choice.id == option) {
            return Err(OpError::Invalid(format!(
                "approval {id} has no option {option}"
            )));
        }
        if let Some(waiting) = self.pending.remove(id) {
            let reply = Reply {
                option,
                fields: std::collections::BTreeMap::new(),
            };
            waiting
                .answer
                .try_send(reply)
                .map_err(|_| OpError::Failed("the approval was cancelled".into()))?;
        }
        cx.emit(WorkspaceEvent::Changed);
        cx.notify();
        Ok(OpResult::Done)
    }
}
