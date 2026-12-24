use async_channel::Sender;
use gpui::{AsyncApp, Entity, WeakEntity};
use kg_domain::{OpError, OpResult, PendingInteractionId, ThreadId};

use crate::host::database::Result;
use crate::workspace::{
    clock::closed, clock::id, clock::time, waiting::Reply, waiting::Waiting, waiting::WaitingKind,
};
use crate::{workspace::core::Workspace, workspace::entity::Thread, workspace::waiting::Requester};

use super::state::Raised;
use crate::thread::interaction::reply::take_reply;
use crate::thread::lookup::thread;
use fields::{trim_label, validate_fields};

mod answer;
mod fields;
mod reply;

pub(crate) use answer::{answer, cancel};

pub(crate) struct Ask {
    pub(crate) id: ThreadId,
    pub(crate) title: String,
    pub(crate) options: Vec<kg_domain::InteractionOption>,
    pub(crate) describe: Vec<(String, String)>,
    pub(crate) other: bool,
    pub(crate) fields: Option<Vec<kg_domain::AskField>>,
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
    let database = crate::workspace::clock::database(this, cx)?;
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
        super::notify::asked(workspace, &thread_id, &asked_title, cx);
        if for_a_person {
            cx.emit(crate::workspace::core::WorkspaceEvent::Notice(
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
        cx.emit(crate::workspace::core::WorkspaceEvent::Changed);
        cx.notify();
    })
    .map_err(closed)?;
    Ok(raised)
}

struct Prepared {
    id: ThreadId,
    title: String,
    options: Vec<kg_domain::InteractionOption>,
    fields: Option<Vec<kg_domain::AskField>>,
    labels: std::collections::BTreeMap<String, String>,
    other: bool,
}

fn prepare(ask: Ask) -> Result<Prepared> {
    let Ask {
        id,
        title,
        options,
        describe,
        other,
        fields,
    } = ask;
    let title = title.trim();
    if title.is_empty() {
        return Err(OpError::Invalid("ask needs a title".into()));
    }
    let mut options: Vec<_> = options
        .into_iter()
        .map(|option| kg_domain::InteractionOption {
            id: option.id.trim().to_owned(),
            label: option.label.trim().to_owned(),
            description: option.description,
            role: option.role,
        })
        .collect();
    if options.len() < 2
        || options
            .iter()
            .any(|option| option.id.is_empty() || option.label.is_empty())
    {
        return Err(OpError::Invalid(
            "ask needs at least two options, each with an id and a label".into(),
        ));
    }
    if options
        .iter()
        .any(|option| option.id == kg_domain::InteractionOption::CANCEL)
    {
        return Err(OpError::Invalid(format!(
            "ask option id {} is reserved for the card's Cancel",
            kg_domain::InteractionOption::CANCEL
        )));
    }
    if other
        && options
            .iter()
            .any(|option| option.id == kg_domain::InteractionOption::OTHER)
    {
        return Err(OpError::Invalid(format!(
            "ask option id {} is reserved for the Other row",
            kg_domain::InteractionOption::OTHER
        )));
    }
    for (option_id, text) in describe {
        let option = options
            .iter_mut()
            .find(|option| option.id == option_id.trim())
            .ok_or_else(|| OpError::Invalid(format!("ask describe names no option {option_id}")))?;
        option.description = Some(trim_label(&text, "description")?);
    }
    let fields = match fields {
        None => Some(Vec::new()),
        Some(fields) => Some(validate_fields(fields)?),
    };
    let labels = options
        .iter()
        .map(|option| (option.id.clone(), option.label.clone()))
        .collect();
    Ok(Prepared {
        id,
        title: title.to_owned(),
        options,
        fields,
        labels,
        other,
    })
}

pub(crate) async fn ask(
    this: &WeakEntity<Workspace>,
    ask: Ask,
    requester: Option<Requester>,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    if cx.update(|cx| Workspace::global(cx).read(cx).blocks_approvals()) {
        return Err(OpError::Invalid(
            crate::workspace::questions::NO_ONE_HERE.into(),
        ));
    }
    let Prepared {
        id,
        title,
        options,
        fields,
        labels,
        other,
    } = prepare(ask)?;
    let thread = thread(this, &id, cx)?;
    if thread.read_with(cx, |thread, _| thread.record.archived_at.is_some()) {
        return Err(OpError::Invalid(format!(
            "thread {id} is archived; ask from an active thread"
        )));
    }
    // An approval's card and a question's card can wait together: the pane draws both, and only
    // another question would take this one's place.
    let database = crate::workspace::clock::database(this, cx)?;
    let claimed = id.clone();
    let open = database
        .call(move |store| {
            Ok(store
                .pending_interactions(&claimed)?
                .iter()
                .any(|asked| asked.fields.is_some()))
        })
        .await?;
    if open {
        return Err(OpError::Invalid(format!(
            "a question is already open on thread {id}; answer it before asking again"
        )));
    }
    if requester.as_ref().is_some_and(Requester::is_gone) {
        return Err(Requester::stopped());
    }
    requester
        .as_ref()
        .inspect(|requester| requester.waiting_for(&title));
    let (answer, receiver) = async_channel::bounded(1);
    let question = Question {
        title,
        detail: None,
        options,
        fields,
        other,
    };
    let raised = raise(this, &thread, question, answer, true, cx).await?;
    let reply = crate::workspace::questions::await_reply(requester.as_ref(), receiver, || {
        withdraw(this, raised.clone(), cx)
    })
    .await?;
    let Ok(reply) = reply else {
        withdraw(this, raised, cx).await?;
        return Ok(OpResult::Answered {
            option: kg_domain::InteractionOption::CANCEL.into(),
            text: String::new(),
        });
    };
    let text = match reply.option.as_str() {
        kg_domain::InteractionOption::OTHER => reply
            .fields
            .get(kg_domain::InteractionOption::OTHER)
            .and_then(|value| value.as_str())
            .unwrap_or_default()
            .to_owned(),
        option => labels
            .get(option)
            .cloned()
            .unwrap_or_else(|| option.to_owned()),
    };
    Ok(OpResult::Answered {
        option: reply.option,
        text,
    })
}

pub(crate) fn take_thread_replies(
    workspace: &mut Workspace,
    thread_id: &ThreadId,
) -> Vec<PendingInteractionId> {
    let ids: Vec<_> = workspace
        .pending
        .iter()
        .filter(|(_, waiting)| matches!(&waiting.kind, WaitingKind::Thread(thread) if thread == thread_id))
        .map(|(id, _)| id.clone())
        .collect();
    for id in &ids {
        workspace.pending.remove(id);
    }
    ids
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
    crate::workspace::clock::changed(this, cx)
}

pub(crate) async fn remove_interactions(
    this: &WeakEntity<Workspace>,
    ids: Vec<kg_domain::PendingInteractionId>,
    cx: &mut AsyncApp,
) -> Result<()> {
    let database = crate::workspace::clock::database(this, cx)?;
    database
        .call(move |store| {
            for id in &ids {
                store.delete_pending_interaction(id)?;
            }
            Ok(())
        })
        .await
}

pub(crate) async fn clear_interactions(
    this: &WeakEntity<Workspace>,
    thread: &Entity<Thread>,
    cx: &mut AsyncApp,
) -> Result<()> {
    let id = thread.read_with(cx, |thread, _| thread.record.id.clone());
    let database = crate::workspace::clock::database(this, cx)?;
    database.call(move |store| clear_pending(store, &id)).await
}

pub(crate) fn clear_pending(store: &kg_store::Store, id: &ThreadId) -> kg_store::Result<()> {
    for interaction in store.pending_interactions(id)? {
        store.delete_pending_interaction(&interaction.id)?;
    }
    Ok(())
}
