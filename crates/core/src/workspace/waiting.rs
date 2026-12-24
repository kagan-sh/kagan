use async_channel::{Receiver, Sender};
use futures::future::{Either, select};
use kg_domain::{ApprovalDetail, InteractionOption, OpError, PendingInteractionId, ThreadId};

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
    pub(crate) answer: Sender<Reply>,
    pub(crate) for_a_person: bool,
}

// How the archived delete's question ended: a person's choice, or a restore or an archive that
// withdrew it because it changed the set the question named.
pub(crate) enum DeleteAnswer {
    Chosen(String),
    Withdrawn,
}
