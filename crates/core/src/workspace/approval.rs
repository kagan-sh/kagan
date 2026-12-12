use async_channel::{Receiver, Sender};
use futures::future::{Either, select};
use gpui_kit::{App, Context, Task};
use kg_domain::{ApprovalDetail, InteractionOption, OpError, OpResult, PendingInteractionId};

use crate::workspace::{Request, Waiting, WaitingKind};
use crate::{Workspace, WorkspaceEvent};

#[derive(Clone, Debug)]
pub struct Approval {
    pub id: PendingInteractionId,
    pub title: String,
    pub detail: Option<ApprovalDetail>,
    pub options: Vec<InteractionOption>,
}

/// The socket connection an op came from. `gone` closes when the connection does. `waiting` hears
/// each question the op puts to the person, so the caller can say what it waits for.
#[derive(Clone, Debug)]
pub struct Requester {
    gone: Receiver<()>,
    waiting: Option<Sender<String>>,
}

impl Requester {
    #[must_use]
    pub fn new(gone: Receiver<()>) -> Self {
        Self {
            gone,
            waiting: None,
        }
    }

    #[must_use]
    pub fn waiting_on(mut self, notices: Sender<String>) -> Self {
        self.waiting = Some(notices);
        self
    }

    pub(crate) fn waiting_for(&self, question: &str) {
        if let Some(notices) = &self.waiting {
            _ = notices.try_send(question.to_owned());
        }
    }

    pub(crate) fn is_gone(&self) -> bool {
        self.gone.is_closed()
    }

    /// `None` when the requester went away first.
    pub(crate) async fn unless_gone<T>(
        requester: Option<&Self>,
        work: impl Future<Output = T>,
    ) -> Option<T> {
        let Some(requester) = requester else {
            return Some(work.await);
        };
        let gone = requester.gone.recv();
        futures::pin_mut!(gone, work);
        match select(gone, work).await {
            Either::Left(_) => None,
            Either::Right((done, _)) => Some(done),
        }
    }

    pub(crate) fn stopped() -> OpError {
        OpError::Failed("the command that asked has stopped".into())
    }
}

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
        cx: &mut App,
    ) -> (PendingInteractionId, Task<Result<String, OpError>>) {
        let id = PendingInteractionId(crate::workspace::id("approval"));
        if requester.as_ref().is_some_and(Requester::is_gone) {
            return (id, Task::ready(Err(Requester::stopped())));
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
            let reply = crate::workspace::await_reply(requester.as_ref(), answered, || async {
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
        cx: &mut App,
    ) -> Task<Result<OpResult, OpError>> {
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
        cx: &mut Context<Self>,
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
            let reply = super::Reply {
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
