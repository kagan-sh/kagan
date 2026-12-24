use std::path::Path;

use kg_domain::{Conversation, ThreadId};

use crate::workspace::WorkspaceHandle;

use super::saved::{codex_kept, codex_matches, kimi_kept, kimi_matches};

pub(super) fn note_when_written(
    handle: &WorkspaceHandle,
    record: &kg_domain::Thread,
    folder: &Path,
    kimi: bool,
) {
    let id = record.id.clone();
    let folder = folder.to_owned();
    handle
        .spawn(move |handle| async move {
            let Ok(runtime) = handle.runtime() else {
                return;
            };
            let Ok(database) = handle.database() else {
                return;
            };
            loop {
                runtime.timer(std::time::Duration::from_secs(1)).await;
                if !running(&handle, &id) {
                    return;
                }
                let thread = id.clone();
                let Ok(stored) = database
                    .call(move |store| store.conversation(&thread))
                    .await
                else {
                    continue;
                };
                let thread = id.clone();
                let Ok(Some(since)) = database
                    .call(move |store| store.last_started(&thread))
                    .await
                else {
                    continue;
                };
                let Ok(root) = handle.update(|workspace, _| {
                    if kimi {
                        workspace.home("KIMI_CODE_HOME", ".kimi-code")
                    } else {
                        workspace.home("CODEX_HOME", ".codex")
                    }
                }) else {
                    return;
                };
                let folder = folder.clone();
                let kept = stored.clone();
                let look = runtime
                    .spawn_blocking(move || {
                        if kimi {
                            let Some(root) = root else {
                                return Look::Missing;
                            };
                            if kept.is_some_and(|conversation| kimi_kept(&root, &conversation)) {
                                return Look::Kept;
                            }
                            Look::Files(kimi_matches(&root, &folder, since))
                        } else {
                            let Some(root) = root else {
                                return Look::Missing;
                            };
                            let sessions = root.join("sessions");
                            if kept.is_some_and(|conversation| codex_kept(&sessions, &conversation))
                            {
                                return Look::Kept;
                            }
                            Look::Files(codex_matches(&sessions, &folder, since))
                        }
                    })
                    .await;
                let Look::Files(matches) = look else {
                    if matches!(look, Look::Kept) {
                        return;
                    }
                    continue;
                };
                let Ok(taken) = database.call(|store| store.conversation_ids()).await else {
                    continue;
                };
                let mut free = matches
                    .into_iter()
                    .filter(|conversation| !taken.contains(conversation));
                let Some(conversation) = free.next() else {
                    continue;
                };
                if free.next().is_some() {
                    continue;
                }
                let thread = id.clone();
                let claim = conversation.clone();
                if database
                    .call(move |store| store.claim_conversation(&thread, &claim, stored, since))
                    .await
                    == Ok(true)
                {
                    return;
                }
            }
        })
        .detach();
}

enum Look {
    Missing,
    Kept,
    Files(Vec<Conversation>),
}

fn running(handle: &WorkspaceHandle, id: &ThreadId) -> bool {
    handle
        .update(|workspace, cx| {
            workspace
                .threads
                .get(id)
                .is_some_and(|thread| thread.read(cx).record.status.live())
        })
        .unwrap_or(false)
}
