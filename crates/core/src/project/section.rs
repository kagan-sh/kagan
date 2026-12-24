use kg_domain::{OpError, OpResult, Section, SectionId, SectionOp};

use crate::common::id;
use crate::host::database::{Database, Result};
use crate::workspace::WorkspaceHandle;

fn named(name: &str) -> Result<String> {
    let name = name.trim();
    if name.is_empty() {
        Err(OpError::Invalid("a section needs a name".into()))
    } else {
        Ok(name.to_owned())
    }
}
pub(crate) async fn section(
    handle: &WorkspaceHandle,
    database: Database,
    op: SectionOp,
) -> Result<OpResult> {
    match op {
        SectionOp::Create { name, thread_id } => {
            let name = named(&name)?;
            if let Some(id) = &thread_id {
                handle.thread(id)?;
            }
            let section = Section {
                id: SectionId(id("sec")),
                name,
            };
            database
                .call(move |store| {
                    store.put_section(&section)?;
                    if let Some(thread_id) = &thread_id {
                        store.set_section(thread_id, Some(&section.id))?;
                    }
                    Ok(())
                })
                .await?;
        }
        SectionOp::Rename { id, name } => {
            let name = named(&name)?;
            database
                .call(move |store| store.rename_section(&id, &name))
                .await?;
        }
        SectionOp::Delete { id } => {
            database
                .call(move |store| store.delete_section(&id))
                .await?;
        }
        SectionOp::File {
            thread_id,
            section_id,
        } => {
            handle.thread(&thread_id)?;
            database
                .call(move |store| store.set_section(&thread_id, section_id.as_ref()))
                .await?;
        }
    }
    handle.refresh().await?;
    Ok(OpResult::Done)
}
