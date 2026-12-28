use kg_domain::{OpError, OpResult, SavedPrompt, SavedPromptId, SavedPromptOp};

use crate::common::{id, missing};
use crate::host::database::{Database, Result};
use crate::workspace::WorkspaceHandle;

pub(crate) async fn run(
    handle: &WorkspaceHandle,
    database: Database,
    op: SavedPromptOp,
    requester: Option<crate::Requester>,
) -> Result<OpResult> {
    match op {
        SavedPromptOp::Add { title, body, .. } => {
            let Some(body) = body else {
                return Err(OpError::Invalid("give the prompt text, or --file".into()));
            };
            let prompt = SavedPrompt {
                id: SavedPromptId(id("svp")),
                title: title.trim().to_owned(),
                body,
                starred: false,
            };
            let stored = prompt.clone();
            database
                .call(move |store| {
                    // A title is one name, as a saved program's is, so the same title is refused.
                    if store.saved_prompt_titled(&stored.title)? {
                        return Err(kg_store::Error::Conflict(format!(
                            "a saved prompt named {} already exists",
                            stored.title
                        )));
                    }
                    store.insert_saved_prompt(&stored)
                })
                .await?;
            handle.changed()?;
            Ok(OpResult::SavedPrompt(prompt))
        }
        SavedPromptOp::Edit { id, title, body } => {
            let title = title.trim().to_owned();
            let shown = id.clone();
            let prompt = database
                .call(move |store| {
                    store.update_saved_prompt(&id, &title, &body)?;
                    store.saved_prompt(&id)
                })
                .await?
                .ok_or_else(|| missing("saved prompt", &shown))?;
            handle.changed()?;
            Ok(OpResult::SavedPrompt(prompt))
        }
        SavedPromptOp::Search { text } => {
            let text = text.trim().to_owned();
            let prompts = database
                .call(move |store| store.search_saved_prompts(&text))
                .await?;
            Ok(OpResult::SavedPrompts(prompts))
        }
        SavedPromptOp::Star { id, starred } => {
            let lookup = id.clone();
            let prompt = database
                .call(move |store| {
                    store.set_saved_prompt_starred(&lookup, starred)?;
                    store.saved_prompt(&lookup)
                })
                .await?
                .ok_or_else(|| missing("saved prompt", &id))?;
            handle.changed()?;
            Ok(OpResult::SavedPrompt(prompt))
        }
        SavedPromptOp::Delete { id } => {
            let lookup = id.clone();
            let prompt = database
                .call(move |store| store.saved_prompt(&lookup))
                .await?
                .ok_or_else(|| missing("saved prompt", &id))?;
            handle
                .approve(
                    None,
                    requester,
                    format!("Delete the saved prompt “{}”?", prompt.title),
                    "Delete",
                )
                .await?;
            database
                .call(move |store| store.delete_saved_prompt(&prompt.id))
                .await?;
            handle.changed()?;
            Ok(OpResult::Done)
        }
        SavedPromptOp::Send { id, thread_id } => {
            let lookup = id.clone();
            let prompt = database
                .call(move |store| store.saved_prompt(&lookup))
                .await?
                .ok_or_else(|| missing("saved prompt", &id))?;
            crate::thread::type_text(handle, &thread_id, &prompt.body, None).await
        }
    }
}
