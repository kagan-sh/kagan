use async_channel::Sender;
use gpui_kit::{App, AsyncApp, Task};

use crate::host::database::Result;
use kg_domain::{
    ApprovalDetail, InteractionOption, OpError, OpResult, OptionRole, PendingInteractionId,
    ThreadId,
};

use crate::Requester;

use super::approval::Approval;
use super::{Request, Workspace, WorkspaceGlobal};

/// What an answer carries back: the chosen option, and the values of a question's fields.
pub(crate) struct Reply {
    pub(crate) option: String,
    pub(crate) fields: std::collections::BTreeMap<String, serde_json::Value>,
}

/// A question that waits for an answer: on a thread, or standalone with an `Approval`.
pub(crate) struct Waiting {
    pub(crate) thread: Option<ThreadId>,
    pub(crate) answer: Sender<Reply>,
    pub(crate) for_a_person: bool,
    pub(crate) approval: Option<Approval>,
}

impl Workspace {
    /// Answers a pending question. Not an `Op`, so the socket and MCP cannot answer.
    /// Only the window calls this, as a person's choice.
    pub fn answer(
        thread_id: &ThreadId,
        interaction_id: PendingInteractionId,
        option_id: String,
        cx: &mut App,
    ) -> Task<Result<OpResult>> {
        Self::answer_fields(
            thread_id,
            interaction_id,
            option_id,
            std::collections::BTreeMap::new(),
            cx,
        )
    }

    /// Answers a pending question, including values for an ask form (decision 144).
    pub fn answer_fields(
        thread_id: &ThreadId,
        interaction_id: PendingInteractionId,
        option_id: String,
        fields: std::collections::BTreeMap<String, serde_json::Value>,
        cx: &mut App,
    ) -> Task<Result<OpResult>> {
        let Some(global) = cx.try_global::<WorkspaceGlobal>() else {
            return Task::ready(Err(OpError::Failed("workspace is not open".into())));
        };
        let workspace = global.0.clone();
        let submitted = workspace.read(cx).submit(Request::Answer {
            thread_id: thread_id.clone(),
            interaction_id,
            option_id,
            fields,
        });
        cx.spawn(async move |_| submitted.await)
    }
    /// Dismisses a question: its row goes, and the asking command is told it was cancelled.
    pub fn cancel_question(
        thread_id: &ThreadId,
        interaction_id: PendingInteractionId,
        cx: &mut App,
    ) -> Task<Result<OpResult>> {
        let Some(global) = cx.try_global::<WorkspaceGlobal>() else {
            return Task::ready(Err(OpError::Failed("workspace is not open".into())));
        };
        let workspace = global.0.clone();
        let submitted = workspace.read(cx).submit(Request::CancelQuestion {
            thread_id: thread_id.clone(),
            interaction_id,
        });
        cx.spawn(async move |_| submitted.await)
    }
    /// Raises a question on the thread and resolves with the chosen option id.
    /// [`Self::answer`] answers it. Fails when the thread
    /// stops or the question is otherwise cancelled.
    #[cfg(any(test, feature = "test"))]
    pub fn ask(
        thread_id: &ThreadId,
        title: String,
        options: Vec<InteractionOption>,
        cx: &mut App,
    ) -> Task<Result<String>> {
        Self::raise_question(thread_id, title, None, options, false, None, cx)
    }
    /// Raises a question a plugin cannot answer, on the thread or standalone. Install, a
    /// provider change, and thread delete use this. [`Self::answer`] still answers it for a
    /// person. The question goes, and the task fails, when the requester goes.
    pub fn ask_for_person(
        thread_id: Option<&ThreadId>,
        requester: Option<Requester>,
        title: String,
        options: Vec<InteractionOption>,
        cx: &mut App,
    ) -> Task<Result<String>> {
        Self::ask_for_person_detail(thread_id, requester, title, None, options, cx)
    }

    /// The same, with the parts an approval card draws under its question.
    pub fn ask_for_person_detail(
        thread_id: Option<&ThreadId>,
        requester: Option<Requester>,
        title: String,
        detail: Option<ApprovalDetail>,
        options: Vec<InteractionOption>,
        cx: &mut App,
    ) -> Task<Result<String>> {
        if Self::global(cx).read(cx).is_preview() {
            return Task::ready(Err(OpError::Invalid(NO_ONE_HERE.into())));
        }
        if let Some(requester) = &requester {
            requester.waiting_for(&title);
        }
        match thread_id {
            Some(thread_id) => {
                Self::raise_question(thread_id, title, detail, options, true, requester, cx)
            }
            None => Self::standalone(title, detail, options, requester, cx),
        }
    }
    fn raise_question(
        thread_id: &ThreadId,
        title: String,
        detail: Option<ApprovalDetail>,
        options: Vec<InteractionOption>,
        for_a_person: bool,
        requester: Option<Requester>,
        cx: &mut App,
    ) -> Task<Result<String>> {
        if requester.as_ref().is_some_and(Requester::is_gone) {
            return Task::ready(Err(Requester::stopped()));
        }
        let Some(global) = cx.try_global::<WorkspaceGlobal>() else {
            return Task::ready(Err(OpError::Failed("workspace is not open".into())));
        };
        let this = global.0.downgrade();
        let thread_id = thread_id.clone();
        cx.spawn(async move |cx| {
            let thread = crate::thread::thread(&this, &thread_id, cx)?;
            if thread.read_with(cx, |thread, _| thread.record.archived_at.is_some()) {
                return Err(OpError::Invalid(format!(
                    "thread {thread_id} is archived; ask from an active thread"
                )));
            }
            let (answer, answered) = async_channel::bounded(1);
            let waiting = Waiting {
                thread: None,
                answer,
                for_a_person,
                approval: None,
            };
            let asked = crate::thread::Question {
                title,
                detail,
                options,
                fields: None,
                other: false,
            };
            let raised = crate::thread::raise(&this, &thread, asked, waiting, cx).await?;
            let Some(answer) = Requester::unless_gone(requester.as_ref(), answered.recv()).await
            else {
                crate::thread::withdraw(&this, raised, cx).await?;
                return Err(Requester::stopped());
            };
            answer.map(|reply| reply.option).map_err(|_| {
                OpError::Failed(format!("the question on thread {thread_id} was cancelled"))
            })
        })
    }
    /// An install, a provider change, a thread delete, or a standalone approval.
    #[must_use]
    pub fn needs_a_person(&self, id: &PendingInteractionId) -> bool {
        self.pending
            .get(id)
            .is_some_and(|waiting| waiting.for_a_person)
    }
}

/// What a question in a preview says: no one can see it there, so it is refused where it starts.
pub const NO_ONE_HERE: &str = "this is a preview kagan; no one can answer here. Run this without KG_DATA_DIR and KG_SOCKET set";

pub(crate) async fn approve(
    thread_id: Option<ThreadId>,
    requester: Option<Requester>,
    question: String,
    verb: &str,
    cx: &mut AsyncApp,
) -> Result<()> {
    let options = vec![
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
            role: Some(OptionRole::Destructive),
        },
    ];
    let answer = cx
        .update(|cx| {
            Workspace::ask_for_person(thread_id.as_ref(), requester, question.clone(), options, cx)
        })
        .await?;
    if answer == InteractionOption::APPROVE {
        Ok(())
    } else {
        Err(OpError::Invalid(format!("declined: {question}")))
    }
}
