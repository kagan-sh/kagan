use async_channel::Sender;
use gpui::{AsyncApp, Entity, WeakEntity};
use kg_domain::{PendingInteractionId, ThreadId, Timestamp};

use super::{
    News, Reply, Waiting, WaitingKind, Workspace, WorkspaceEvent, changed, database, time,
};
use crate::Thread;
use crate::common::{closed, id};
use crate::host::database::Result;

#[derive(Clone)]
pub(crate) struct Raised {
    pub(crate) id: PendingInteractionId,
    thread_id: ThreadId,
    asked_at: Timestamp,
    attention_before: Timestamp,
}

pub(crate) struct Question {
    pub(crate) title: String,
    pub(crate) detail: Option<kg_domain::ApprovalDetail>,
    pub(crate) options: Vec<kg_domain::InteractionOption>,
    pub(crate) fields: Option<Vec<kg_domain::AskField>>,
    pub(crate) other: bool,
}

pub(crate) async fn raise(
    this: &WeakEntity<Workspace>,
    thread: &Entity<Thread>,
    question: Question,
    answer: Sender<Reply>,
    for_a_person: bool,
    cx: &mut AsyncApp,
) -> Result<Raised> {
    let interaction = kg_domain::PendingInteraction {
        id: kg_domain::PendingInteractionId(id("interaction")),
        thread_id: thread.read_with(cx, |thread, _| thread.record.id.clone()),
        title: question.title,
        options: question.options,
        fields: question.fields,
        detail: question.detail,
        other: question.other,
        created_at: time(this, cx)?,
    };
    let saved = interaction.clone();
    let database = database(this, cx)?;
    let attention_before = database
        .call(move |store| {
            let before = store
                .thread(&saved.thread_id)?
                .map_or(saved.created_at, |thread| thread.latest_attention_at);
            store.put_pending_interaction(&saved)?;
            store.set_attention(&saved.thread_id, saved.created_at)?;
            Ok(before)
        })
        .await?;
    let thread_id = interaction.thread_id.clone();
    let interaction_id = interaction.id.clone();
    let created_at = interaction.created_at;
    let asked_title = interaction.title.clone();
    let raised = Raised {
        id: interaction_id.clone(),
        thread_id: thread_id.clone(),
        asked_at: created_at,
        attention_before,
    };
    this.update(cx, |workspace, cx| {
        (workspace.tell_parent)(workspace, &thread_id, News::Asked(&asked_title), cx);
        if for_a_person {
            cx.emit(WorkspaceEvent::Notice(
                thread_id.clone(),
                kg_domain::NotifyReason::Asked,
            ));
        }
        let waiting = Waiting {
            kind: WaitingKind::Thread(thread_id),
            answer,
            for_a_person,
        };
        workspace.pending.insert(interaction_id, waiting);
        thread.update(cx, |thread, cx| {
            thread.record.latest_attention_at = created_at;
            cx.notify();
        });
        workspace.touch();
        cx.emit(WorkspaceEvent::Changed);
        cx.notify();
    })
    .map_err(closed)?;
    Ok(raised)
}

pub(crate) fn take_reply(workspace: &mut Workspace, id: &PendingInteractionId) -> Option<Waiting> {
    workspace.pending.remove(id)
}

/// Drops a question whose requester went away, so no answer can reach it, and the attention it
/// raised unless newer attention came since.
pub(crate) async fn withdraw(
    this: &WeakEntity<Workspace>,
    raised: Raised,
    cx: &mut AsyncApp,
) -> Result<()> {
    let database = this
        .update(cx, |workspace, _| {
            take_reply(workspace, &raised.id);
            workspace.database.clone()
        })
        .map_err(closed)?;
    database
        .call(move |store| {
            // The person's cancel takes the row itself; the attention it raised is what is left.
            if let Err(error) = store.delete_pending_interaction(&raised.id)
                && !matches!(error, kg_store::Error::NotFound { .. })
            {
                return Err(error);
            }
            if store
                .thread(&raised.thread_id)?
                .is_some_and(|thread| thread.latest_attention_at == raised.asked_at)
            {
                store.set_attention(&raised.thread_id, raised.attention_before)?;
            }
            Ok(())
        })
        .await?;
    Workspace::refresh(this, cx).await?;
    changed(this, cx)
}
