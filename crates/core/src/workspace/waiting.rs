use async_channel::{Receiver, Sender};
use futures::future::{Either, select};
use kg_domain::{
    ApprovalDetail, InteractionOption, OpError, PendingInteractionId, ThreadId, Timestamp,
};

use crate::host::database::Result;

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
    remote: bool,
}

impl Requester {
    #[must_use]
    pub fn new(gone: Receiver<()>) -> Self {
        Self {
            gone,
            waiting: None,
            remote: false,
        }
    }

    #[must_use]
    pub fn remote(mut self) -> Self {
        self.remote = true;
        self
    }

    #[must_use]
    pub fn waiting_on(mut self, notices: Sender<String>) -> Self {
        self.waiting = Some(notices);
        self
    }

    pub(crate) fn is_remote(&self) -> bool {
        self.remote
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

/// What an answer carries back: the chosen option, and the values of a question's fields.
pub(crate) struct Reply {
    pub(crate) option: String,
    pub(crate) fields: std::collections::BTreeMap<String, serde_json::Value>,
}

/// A question that waits for an answer: on a thread, or standalone with an `Approval`.
pub(crate) enum WaitingKind {
    Thread(ThreadId),
    Standalone(Approval),
}

pub(crate) struct Waiting {
    pub(crate) kind: WaitingKind,
    pub(crate) interaction: kg_domain::PendingInteraction,
    pub(crate) answer: Sender<Reply>,
    pub(crate) for_a_person: bool,
}

impl Waiting {
    pub(crate) fn standalone(
        id: PendingInteractionId,
        title: String,
        detail: Option<ApprovalDetail>,
        options: Vec<InteractionOption>,
        created_at: Timestamp,
        answer: Sender<Reply>,
    ) -> Self {
        let interaction = kg_domain::PendingInteraction {
            id: id.clone(),
            thread_id: ThreadId(String::new()),
            title: title.clone(),
            options: options.clone(),
            fields: None,
            detail: detail.clone(),
            other: false,
            created_at,
        };
        Self {
            kind: WaitingKind::Standalone(Approval {
                id,
                title,
                detail,
                options,
            }),
            interaction,
            answer,
            for_a_person: true,
        }
    }
}

#[derive(Clone)]
pub(crate) struct Raised {
    pub(crate) id: PendingInteractionId,
    pub(super) thread_id: ThreadId,
    pub(super) asked_at: Timestamp,
    pub(super) attention_before: Timestamp,
}

pub(crate) async fn await_reply<F, Fut>(
    requester: Option<&Requester>,
    answered: async_channel::Receiver<Reply>,
    on_gone: F,
) -> Result<std::result::Result<Reply, async_channel::RecvError>>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = Result<()>>,
{
    let Some(reply) = Requester::unless_gone(requester, answered.recv()).await else {
        on_gone().await?;
        return Err(Requester::stopped());
    };
    Ok(reply)
}

pub(crate) struct Question {
    pub(crate) title: String,
    pub(crate) detail: Option<kg_domain::ApprovalDetail>,
    pub(crate) options: Vec<kg_domain::InteractionOption>,
    pub(crate) fields: Option<Vec<kg_domain::AskField>>,
    pub(crate) other: bool,
}
