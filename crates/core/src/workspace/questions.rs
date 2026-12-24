use std::collections::BTreeMap;

use kg_domain::{
    ApprovalDetail, InteractionOption, OpError, OpResult, OptionRole, PendingInteractionId,
    ThreadId,
};

use crate::host::database::Result;
use crate::runtime::RuntimeTask;

use super::model::WorkspaceHandle;
use super::waiting::Question;
use super::waiting::{Reply, await_reply};
use super::{ConfirmRole, Request, Requester, Workspace, WorkspaceCx};

impl WorkspaceHandle {
    /// Answers a pending question. Not an `Op`, so the socket and MCP cannot answer.
    /// Only the window calls this, as a person's choice.
    pub fn answer(
        &self,
        thread_id: &ThreadId,
        interaction_id: PendingInteractionId,
        option_id: String,
    ) -> RuntimeTask<Result<OpResult>> {
        self.answer_fields(thread_id, interaction_id, option_id, BTreeMap::new())
    }

    /// Answers a pending question, including values for an ask form.
    pub fn answer_fields(
        &self,
        thread_id: &ThreadId,
        interaction_id: PendingInteractionId,
        option_id: String,
        fields: BTreeMap<String, serde_json::Value>,
    ) -> RuntimeTask<Result<OpResult>> {
        let thread_id = thread_id.clone();
        let submit = self.submit(Request::Answer {
            thread_id,
            interaction_id,
            option_id,
            fields,
        });
        self.spawn(move |_| submit)
    }

    /// Dismisses a question: its row goes, and the asking command is told it was cancelled.
    pub fn cancel_question(
        &self,
        thread_id: &ThreadId,
        interaction_id: PendingInteractionId,
    ) -> RuntimeTask<Result<OpResult>> {
        let thread_id = thread_id.clone();
        let submit = self.submit(Request::CancelQuestion {
            thread_id,
            interaction_id,
        });
        self.spawn(move |_| submit)
    }

    #[doc = "Answers a standalone approval from native UI only; no operation exposes this method."]
    pub fn answer_standalone(
        &self,
        interaction_id: PendingInteractionId,
        option_id: String,
    ) -> RuntimeTask<Result<OpResult>> {
        let submit = self.submit(Request::AnswerStandalone {
            interaction_id,
            option_id,
        });
        self.spawn(move |_| submit)
    }

    /// Raises a question on the thread and resolves with the chosen option id.
    /// [`Self::answer`] answers it. Fails when the thread
    /// stops or the question is otherwise cancelled.
    #[cfg(any(test, feature = "test"))]
    pub fn ask(
        &self,
        thread_id: &ThreadId,
        title: String,
        options: Vec<InteractionOption>,
    ) -> RuntimeTask<Result<String>> {
        self.raise_question(thread_id.clone(), title, None, options, false, None)
    }
    /// Raises a question a plugin cannot answer, on the thread or standalone. Install, a
    /// provider change, and thread delete use this. [`Self::answer`] still answers it for a
    /// person. The question goes, and the task fails, when the requester goes.
    pub fn ask_for_person(
        &self,
        thread_id: Option<&ThreadId>,
        requester: Option<Requester>,
        title: String,
        options: Vec<InteractionOption>,
    ) -> RuntimeTask<Result<String>> {
        self.ask_for_person_detail(thread_id, requester, title, None, options)
    }

    /// The same, with the parts an approval card draws under its question.
    pub fn ask_for_person_detail(
        &self,
        thread_id: Option<&ThreadId>,
        requester: Option<Requester>,
        title: String,
        detail: Option<ApprovalDetail>,
        options: Vec<InteractionOption>,
    ) -> RuntimeTask<Result<String>> {
        if self
            .read(|workspace, _| workspace.blocks_approvals())
            .unwrap_or(false)
        {
            return RuntimeTask::ready(Err(OpError::Invalid(NO_ONE_HERE.into())));
        }
        if let Some(requester) = &requester {
            requester.waiting_for(&title);
        }
        match thread_id {
            Some(thread_id) => {
                self.raise_question(thread_id.clone(), title, detail, options, true, requester)
            }
            None => standalone(self, title, detail, options, requester).1,
        }
    }

    fn raise_question(
        &self,
        thread_id: ThreadId,
        title: String,
        detail: Option<ApprovalDetail>,
        options: Vec<InteractionOption>,
        for_a_person: bool,
        requester: Option<Requester>,
    ) -> RuntimeTask<Result<String>> {
        if requester.as_ref().is_some_and(Requester::is_gone) {
            return RuntimeTask::ready(Err(Requester::stopped()));
        }
        self.spawn(move |handle| async move {
            if handle.read_thread(&thread_id, |thread| thread.record.archived_at.is_some())? {
                return Err(OpError::Invalid(format!(
                    "thread {thread_id} is archived; ask from an active thread"
                )));
            }
            let (answer, answered) = async_channel::bounded(1);
            let asked = Question {
                title,
                detail,
                options,
                fields: None,
                other: false,
            };
            let raised = handle
                .raise(&thread_id, asked, answer, for_a_person)
                .await?;
            let reply =
                await_reply(requester.as_ref(), answered, || handle.withdraw(raised)).await?;
            reply.map(|reply| reply.option).map_err(|_| {
                OpError::Failed(format!("the question on thread {thread_id} was cancelled"))
            })
        })
    }

    pub fn confirm(
        &self,
        thread_id: Option<&ThreadId>,
        requester: Option<Requester>,
        question: String,
        detail: Option<ApprovalDetail>,
        verb: &str,
        role: ConfirmRole,
    ) -> RuntimeTask<Result<()>> {
        let options = Workspace::confirm_options(verb, role);
        let refusal = format!("declined: {question}");
        let thread_id = thread_id.cloned();
        self.spawn(move |handle| async move {
            let asked = handle.ask_for_person_detail(
                thread_id.as_ref(),
                requester,
                question,
                detail,
                options,
            );
            if asked.await? == InteractionOption::APPROVE {
                Ok(())
            } else {
                Err(OpError::Invalid(refusal))
            }
        })
    }
}

fn standalone(
    handle: &WorkspaceHandle,
    title: String,
    detail: Option<ApprovalDetail>,
    options: Vec<InteractionOption>,
    requester: Option<Requester>,
) -> (PendingInteractionId, RuntimeTask<Result<String>>) {
    let id = PendingInteractionId(crate::common::id("approval"));
    if requester.as_ref().is_some_and(Requester::is_gone) {
        return (id, RuntimeTask::ready(Err(Requester::stopped())));
    }
    let (answer, answered) = async_channel::bounded(1);
    let inserted = handle.update(|workspace, cx| {
        workspace.pending.insert(
            id.clone(),
            super::Waiting {
                kind: super::WaitingKind::Standalone(super::waiting::Approval {
                    id: id.clone(),
                    title,
                    detail,
                    options,
                }),
                answer,
                for_a_person: true,
            },
        );
        cx.emit(crate::WorkspaceEvent::Open);
        cx.emit(crate::WorkspaceEvent::Changed);
        cx.notify();
    });
    if let Err(error) = inserted {
        return (id, RuntimeTask::ready(Err(error)));
    }
    let asked_id = id.clone();
    let handle = handle.clone();
    let task = handle.spawn(move |handle| async move {
        let reply = await_reply(requester.as_ref(), answered, || async {
            let _ = handle.update(|workspace, cx| {
                workspace.pending.remove(&asked_id);
                cx.emit(crate::WorkspaceEvent::Changed);
                cx.notify();
            });
            Ok(())
        })
        .await?;
        reply
            .map(|reply| reply.option)
            .map_err(|_| OpError::Failed("the approval was cancelled".into()))
    });
    (id, task)
}

impl Workspace {
    /// An install, a provider change, a thread delete, or a standalone approval.
    #[must_use]
    pub fn needs_a_person(&self, id: &PendingInteractionId) -> bool {
        self.pending
            .get(id)
            .is_some_and(|waiting| waiting.for_a_person)
    }

    #[must_use]
    pub fn confirm_options(verb: &str, role: ConfirmRole) -> Vec<InteractionOption> {
        vec![
            InteractionOption {
                id: InteractionOption::DECLINE.into(),
                label: "Cancel".into(),
                description: None,
                role: Some(OptionRole::Safe),
            },
            InteractionOption {
                id: InteractionOption::APPROVE.into(),
                label: verb.into(),
                description: None,
                role: Some(role.option_role()),
            },
        ]
    }

    pub(crate) fn answer_approval(
        &mut self,
        id: &PendingInteractionId,
        option: String,
        cx: &mut WorkspaceCx,
    ) -> Result<OpResult> {
        let approval = self
            .pending
            .get(id)
            .and_then(|waiting| match &waiting.kind {
                super::WaitingKind::Standalone(approval) => Some(approval),
                super::WaitingKind::Thread(_) => None,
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
                fields: BTreeMap::new(),
            };
            waiting
                .answer
                .try_send(reply)
                .map_err(|_| OpError::Failed("the approval was cancelled".into()))?;
        }
        cx.emit(crate::WorkspaceEvent::Changed);
        cx.notify();
        Ok(OpResult::Done)
    }
}

/// What a question in a preview says: no one can see it there, so it is refused where it starts.
pub const NO_ONE_HERE: &str = "this is a preview kagan; no one can answer here. Run this without KG_DATA_DIR and KG_SOCKET set";

impl Workspace {
    // A restore or an archive changed the set the archived delete's question named, so the
    // question goes and the delete asks again with the words it now has.
    pub(crate) fn withdraw_delete_questions(&mut self, cx: &mut WorkspaceCx) {
        for id in std::mem::take(&mut self.archived_delete_questions) {
            let Some(waiting) = self.pending.remove(&id) else {
                continue;
            };
            let _ = waiting.answer.try_send(Reply {
                option: InteractionOption::DECLINE.into(),
                fields: BTreeMap::new(),
            });
            cx.emit(crate::WorkspaceEvent::Changed);
            cx.notify();
        }
    }
}

// How the archived delete's question ended: a person's choice, or a restore or an archive that
// withdrew it because it changed the set the question named.
pub(crate) enum DeleteAnswer {
    Chosen(String),
    Withdrawn,
}

// The archived delete's own question: it keeps its id while it waits, so a restore can withdraw it
// and the delete can ask again with the set it now names.
pub(crate) async fn ask_archived_delete(
    question: String,
    requester: Option<Requester>,
    handle: &WorkspaceHandle,
) -> Result<DeleteAnswer> {
    if handle.read(|workspace, _| workspace.blocks_approvals())? {
        return Err(OpError::Invalid(NO_ONE_HERE.into()));
    }
    let (id, asked) = standalone(
        handle,
        question,
        None,
        Workspace::confirm_options("Delete", ConfirmRole::Destructive),
        requester,
    );
    handle.update(|workspace, _| {
        workspace.archived_delete_questions.insert(id.clone());
    })?;
    let answer = asked.await;
    // A withdrawal empties the set before it answers, so the id is gone when the answer lands.
    let still_waiting =
        handle.update(|workspace, _| workspace.archived_delete_questions.remove(&id))?;
    let answer = answer?;
    Ok(if still_waiting {
        DeleteAnswer::Chosen(answer)
    } else {
        DeleteAnswer::Withdrawn
    })
}
