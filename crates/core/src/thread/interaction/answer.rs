use gpui::{AsyncApp, WeakEntity};
use kg_domain::{OpError, OpResult, ThreadId};

use super::fields::{capped_answer, check_answer_fields};
use super::reply::take_reply;
use crate::host::database::Result;
use crate::thread::lookup::thread;
use crate::workspace::core::Workspace;
use crate::workspace::{clock::closed, clock::missing, waiting::WaitingKind};

pub(crate) async fn answer(
    this: &WeakEntity<Workspace>,
    id: ThreadId,
    interaction_id: kg_domain::PendingInteractionId,
    option_id: String,
    fields: std::collections::BTreeMap<String, serde_json::Value>,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    thread(this, &id, cx)?;
    let database = crate::workspace::clock::database(this, cx)?;
    let pending_id = id.clone();
    let pending = database
        .call(move |store| store.pending_interactions(&pending_id))
        .await?;
    let interaction = pending
        .iter()
        .find(|interaction| interaction.id == interaction_id)
        .ok_or_else(|| missing("pending interaction", &interaction_id))?;
    let other = interaction.other && option_id == kg_domain::InteractionOption::OTHER;
    if !interaction
        .options
        .iter()
        .any(|option| option.id == option_id)
        && !other
    {
        return Err(OpError::Invalid("unknown interaction option".into()));
    }
    let mut fields = fields;
    let typed = fields.remove(kg_domain::InteractionOption::OTHER);
    let typed = match (other, typed) {
        (true, Some(serde_json::Value::String(text))) => {
            let text = text.trim().to_owned();
            if text.is_empty() {
                return Err(OpError::Invalid("an Other answer needs some text".into()));
            }
            Some(capped_answer(text)?)
        }
        (true, _) => {
            return Err(OpError::Invalid(
                "an Other answer needs the other field".into(),
            ));
        }
        (false, Some(_)) => {
            return Err(OpError::Invalid(
                "ask answer has unknown field other".into(),
            ));
        }
        (false, None) => None,
    };
    let mut fields = match &interaction.fields {
        Some(declared) => check_answer_fields(declared, fields)?,
        None if fields.is_empty() => fields,
        None => {
            return Err(OpError::Invalid("this question has no form fields".into()));
        }
    };
    let text = match &typed {
        Some(text) => text.clone(),
        None => interaction
            .options
            .iter()
            .find(|option| option.id == option_id)
            .map_or_else(String::new, |option| option.label.clone()),
    };
    if let Some(text) = typed {
        fields.insert(
            kg_domain::InteractionOption::OTHER.to_owned(),
            serde_json::Value::String(text),
        );
    }
    let title = interaction.title.clone();
    let chosen = option_id.clone();
    let reply = crate::workspace::waiting::Reply {
        option: option_id,
        fields: fields.clone(),
    };
    this.update(cx, |workspace, _| {
        if let Some(waiting) = take_reply(workspace, &interaction_id) {
            waiting.answer.try_send(reply).map_err(closed)
        } else {
            Err(OpError::Invalid(
                "nothing is waiting for this answer any more".into(),
            ))
        }
    })
    .map_err(closed)??;
    database
        .call(move |store| store.delete_pending_interaction(&interaction_id))
        .await?;
    // An approval is answered on its card, so only a question leaves the transcript's one line.
    if interaction.fields.is_some() {
        Workspace::events(
            this,
            id,
            vec![kg_domain::EventKind::Answered {
                title,
                option: chosen,
                fields,
                text,
            }],
            cx,
        )
        .await?;
    }
    crate::workspace::clock::changed(this, cx)?;
    Ok(OpResult::Done)
}

/// Resolves a question as dismissed: its row goes, and the asking command is told it was
/// cancelled. No `answered` event is written, because the person chose nothing. The question
/// must be this thread's, so a stale id cannot dismiss another thread's ask.
pub(crate) async fn cancel(
    this: &WeakEntity<Workspace>,
    id: ThreadId,
    interaction_id: kg_domain::PendingInteractionId,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    thread(this, &id, cx)?;
    let database = crate::workspace::clock::database(this, cx)?;
    this.update(cx, |workspace, cx| {
        let Some(waiting) = workspace.pending.remove(&interaction_id) else {
            return Err(missing("pending interaction", &interaction_id));
        };
        if !matches!(&waiting.kind, WaitingKind::Thread(thread) if *thread == id) {
            workspace.pending.insert(interaction_id.clone(), waiting);
            return Err(OpError::Invalid(format!(
                "pending interaction {interaction_id} is not on thread {id}"
            )));
        }
        cx.emit(crate::workspace::core::WorkspaceEvent::Changed);
        cx.notify();
        Ok(())
    })
    .map_err(closed)??;
    database
        .call(move |store| store.delete_pending_interaction(&interaction_id))
        .await?;
    crate::workspace::clock::changed(this, cx)?;
    Ok(OpResult::Done)
}
