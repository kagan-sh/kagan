use kg_domain::{EventKind, MessageOrigin, OpError, OpResult, Role, ThreadId};

use super::attach::{self, Prepared};
use super::control::{NO_AGENT, ready, running, send};
use super::link::{AcpCommand, FileSupport};
use super::mention;
use super::wire;
use crate::host::database::Result;
use crate::thread::turn_state::Signal;
use crate::workspace::WorkspaceHandle;

async fn fallback_history(handle: &WorkspaceHandle, id: &ThreadId) -> Result<Option<String>> {
    let database = handle.database()?;
    let lookup = id.clone();
    let latest_notice = database
        .call(move |store| {
            store.events(
                &lookup,
                kg_store::SeqRange::ALL,
                Some(1),
                kg_domain::Order::Desc,
                Some("notice"),
            )
        })
        .await?
        .into_iter()
        .next();
    let mut notices = latest_notice.into_iter().collect::<Vec<_>>();
    if !notices.iter().any(|event| match &event.kind {
        EventKind::Notice { text, .. } => crate::thread::history::is_fallback_notice(text),
        _ => false,
    }) {
        let lookup = id.clone();
        notices = database
            .call(move |store| {
                store.events(
                    &lookup,
                    kg_store::SeqRange::ALL,
                    Some(32),
                    kg_domain::Order::Desc,
                    Some("notice"),
                )
            })
            .await?;
    }
    let Some(marker) = notices.iter().find_map(|event| match &event.kind {
        EventKind::Notice { text, .. } if crate::thread::history::is_fallback_notice(text) => {
            Some(event.seq)
        }
        _ => None,
    }) else {
        return Ok(None);
    };
    let notice_seq = marker;
    let lookup = id.clone();
    let latest_message = database
        .call(move |store| {
            store.events(
                &lookup,
                kg_store::SeqRange::ALL,
                Some(1),
                kg_domain::Order::Desc,
                Some("message"),
            )
        })
        .await?
        .into_iter()
        .next();
    if latest_message.is_some_and(|message| message.seq > notice_seq) {
        return Ok(None);
    }
    let lookup = id.clone();
    let mut prior = database
        .call(move |store| {
            store.events(
                &lookup,
                kg_store::SeqRange {
                    after: None,
                    before: Some(notice_seq),
                },
                Some(20),
                kg_domain::Order::Desc,
                Some("message"),
            )
        })
        .await?;
    prior.reverse();
    let history = crate::thread::history::bounded_history(prior);
    if history.is_empty() {
        return Ok(None);
    }
    Ok(Some(history))
}

pub(crate) async fn prompt(
    handle: &WorkspaceHandle,
    id: &ThreadId,
    text: &str,
    attachments: Vec<kg_domain::Attachment>,
    origin: Option<MessageOrigin>,
) -> Result<OpResult> {
    check_prompt(handle, id, text, &attachments)?;
    if busy(handle, id)? {
        // One prompt runs at a time: a message sent while it does waits its turn.
        return crate::thread::queue::send(handle, id, text.to_owned(), attachments, origin).await;
    }
    send_message(handle, id, text, attachments, origin, OnBusy::Queue).await
}

pub(crate) async fn queued_prompt(
    handle: &WorkspaceHandle,
    id: &ThreadId,
    text: &str,
    attachments: Vec<kg_domain::Attachment>,
    origin: Option<MessageOrigin>,
) -> Result<OpResult> {
    check_prompt(handle, id, text, &attachments)?;
    send_message(handle, id, text, attachments, origin, OnBusy::Send).await
}

fn check_prompt(
    handle: &WorkspaceHandle,
    id: &ThreadId,
    text: &str,
    attachments: &[kg_domain::Attachment],
) -> Result<()> {
    handle.thread(id)?;
    if !running(handle, id)? {
        return Err(OpError::Invalid(NO_AGENT.into()));
    }
    if text.trim().is_empty() && attachments.is_empty() {
        return Err(OpError::Invalid("type a prompt".into()));
    }
    // The session's open names what the agent takes. Before it, a prompt with files says so
    // rather than claiming a capability the agent has not spoken about yet.
    checked_files(handle, id, attachments)?;
    Ok(())
}

fn busy(handle: &WorkspaceHandle, id: &ThreadId) -> Result<bool> {
    Ok(handle.read_thread(id, |thread| thread.turn.open())?
        || crate::thread::queue::draining(handle, id))
}

#[derive(Clone, Copy)]
enum OnBusy {
    Queue,
    Send,
}

async fn send_message(
    handle: &WorkspaceHandle,
    id: &ThreadId,
    text: &str,
    attachments: Vec<kg_domain::Attachment>,
    origin: Option<MessageOrigin>,
    on_busy: OnBusy,
) -> Result<OpResult> {
    let seeded = fallback_history(handle, id).await?;
    let prepared = prepare_turn(handle, id, text, attachments).await?;
    // A turn that opened while the files were read takes this one as a waiting message too.
    if matches!(on_busy, OnBusy::Queue) && busy(handle, id)? {
        let mut queued = prepared.stored;
        queued.extend(prepared.carried);
        return crate::thread::queue::send(handle, id, text.to_owned(), queued, origin).await;
    }
    match seeded {
        Some(history) => {
            send_turn(
                handle,
                id,
                text,
                prepared,
                Opening::History(&history),
                origin,
            )
            .await
        }
        None => send_turn(handle, id, text, prepared, Opening::Fresh, origin).await,
    }
}

pub(crate) async fn edit_turn(
    handle: &WorkspaceHandle,
    id: &ThreadId,
    text: &str,
    attachments: Vec<kg_domain::Attachment>,
    opening: Opening<'_>,
    origin: Option<MessageOrigin>,
) -> Result<OpResult> {
    let prepared = prepare_turn(handle, id, text, attachments).await?;
    send_turn(handle, id, text, prepared, opening, origin).await
}

pub(super) enum Opening<'a> {
    Fresh,
    History(&'a str),
    Edit(&'a str),
}

struct PreparedTurn {
    attached: Vec<String>,
    carried: Vec<kg_domain::Attachment>,
    stored: Vec<kg_domain::Attachment>,
    blocks: Vec<wire::ContentBlock>,
}

async fn prepare_turn(
    handle: &WorkspaceHandle,
    id: &ThreadId,
    text: &str,
    attachments: Vec<kg_domain::Attachment>,
) -> Result<PreparedTurn> {
    handle.thread(id)?;
    let support = checked_files(handle, id, &attachments)?;
    let attached: Vec<String> = attachments
        .iter()
        .filter_map(|attachment| match attachment {
            kg_domain::Attachment::Mention {
                of: kg_domain::MentionOf::Thread,
                uri,
                ..
            } => uri.strip_prefix("kg://thread/").map(str::to_owned),
            _ => None,
        })
        .collect();
    let carried: Vec<kg_domain::Attachment> = attachments
        .iter()
        .filter(|attachment| matches!(attachment, kg_domain::Attachment::Mention { .. }))
        .cloned()
        .collect();
    let Prepared { blocks, stored } = match support {
        Some(support) => prepare(handle, id, text, attachments, support).await?,
        None => attach::text_only(text.to_owned()),
    };
    Ok(PreparedTurn {
        attached,
        carried,
        stored,
        blocks,
    })
}

async fn send_turn(
    handle: &WorkspaceHandle,
    id: &ThreadId,
    text: &str,
    prepared: PreparedTurn,
    opening: Opening<'_>,
    origin: Option<MessageOrigin>,
) -> Result<OpResult> {
    let PreparedTurn {
        attached,
        carried: _,
        mut stored,
        mut blocks,
    } = prepared;
    let thread = id.clone();
    let folder = handle.thread_folder(&thread)?;
    let mut targets = mention::find(&folder, text);
    for target in attached.into_iter().map(mention::Target::Thread) {
        if !targets.contains(&target) {
            targets.push(target);
        }
    }
    let mentions: Vec<mention::Mention> = targets
        .into_iter()
        .filter_map(|target| described(handle, &folder, target))
        .collect();
    if let Some(lead) = match opening {
        Opening::History(lead) | Opening::Edit(lead) => Some(lead),
        Opening::Fresh => None,
    } {
        blocks.insert(
            0,
            wire::ContentBlock::Text(wire::TextContent::new(lead.to_owned())),
        );
    }
    blocks.extend(mentions.iter().map(mention::Mention::block));
    stored.extend(mentions.iter().map(mention::Mention::attachment));
    if let Some(note) = mention::prompt_note(&mentions) {
        append_note(&mut blocks, note);
    }
    handle.hold(crate::workspace::Hold::Prompt).await;
    ready(handle, id)?;
    let now = handle.runtime()?.now();
    handle.update_thread(&thread, |thread| {
        thread.turn.apply(Signal::Prompt, now);
        thread.busy = thread.turn.open();
    })?;
    handle.update(|workspace, _| workspace.watch.wake())?;
    let kinds = vec![
        EventKind::Message {
            role: Role::User,
            text: text.to_owned(),
            message_id: None,
            origin,
            attachments: stored,
        },
        EventKind::TurnStarted,
    ];
    let at = handle.time()?;
    let seqs = handle.events_at(id.clone(), at, kinds).await?;
    let seq = seqs
        .first()
        .copied()
        .ok_or_else(|| OpError::Failed("the message was not written".into()))?;
    handle.update(|workspace, _| {
        if let Some(acp) = workspace.runs.get_mut(id).and_then(|run| run.acp.as_mut()) {
            acp.prompted = Some(seq);
        }
    })?;
    if let Err(error) = send(handle, id, AcpCommand::Prompt(blocks)) {
        handle.update(|workspace, _| {
            if let Some(acp) = workspace.runs.get_mut(id).and_then(|run| run.acp.as_mut()) {
                acp.prompted = None;
            }
        })?;
        handle.update_thread(&thread, |thread| {
            thread.turn.apply(Signal::Ended, now);
            thread.busy = thread.turn.open();
        })?;
        let _ = handle
            .events(
                id.clone(),
                vec![EventKind::TurnEnded {
                    outcome: kg_domain::TurnOutcome::Interrupted,
                    error: Some(error.to_string()),
                }],
            )
            .await;
        return Err(error);
    }
    Ok(OpResult::Done)
}

fn append_note(blocks: &mut Vec<wire::ContentBlock>, note: String) {
    let first_text = blocks.iter_mut().find_map(|block| match block {
        wire::ContentBlock::Text(content) => Some(&mut content.text),
        _ => None,
    });
    match first_text {
        Some(text) => {
            text.push_str("\n\n");
            text.push_str(&note);
        }
        None => blocks.push(wire::ContentBlock::Text(wire::TextContent::new(note))),
    }
}

// What one named thing becomes on the wire: a file or folder is its own address, and a thread or
// project is its id plus the command that reads it, because the agent has no other way to open it.
fn described(
    handle: &WorkspaceHandle,
    folder: &std::path::Path,
    target: mention::Target,
) -> Option<mention::Mention> {
    use mention::Target;
    match target {
        Target::File(path) => file(folder, &path, false),
        Target::Folder(path) => file(folder, &path, true),
        Target::Thread(id) => {
            let title = handle
                .update(|workspace, _| {
                    workspace
                        .thread(&ThreadId(id.clone()))
                        .map(|thread| thread.record().title.clone())
                })
                .ok()
                .flatten()?;
            Some(mention::Mention {
                name: title,
                title: format!("thread {id}"),
                uri: format!("kg://thread/{id}"),
                description: Some(format!(
                    "kagan thread {id}; `kg thread events {id} --json` reads it"
                )),
                of: Some(kg_domain::MentionOf::Thread),
            })
        }
        Target::Project(id) => {
            let title = handle
                .update(|workspace, _| {
                    workspace
                        .project(&kg_domain::ProjectId(id.clone()))
                        .map(|project| project.record().name.clone())
                })
                .ok()
                .flatten()?;
            Some(mention::Mention {
                name: title,
                title: format!("project {id}"),
                uri: format!("kg://project/{id}"),
                description: Some(format!(
                    "kagan project {id}; `kg project get {id} --json` reads it"
                )),
                of: Some(kg_domain::MentionOf::Project),
            })
        }
    }
}

fn file(folder: &std::path::Path, path: &str, is_folder: bool) -> Option<mention::Mention> {
    let full = folder.join(path);
    let name = full.file_name().map_or_else(
        || path.to_owned(),
        |name| name.to_string_lossy().into_owned(),
    );
    let title = if is_folder {
        format!("{}/", path.trim_end_matches('/'))
    } else {
        path.to_owned()
    };
    Some(mention::Mention {
        name,
        title,
        uri: url::Url::from_file_path(&full).ok()?.to_string(),
        description: None,
        of: is_folder.then_some(kg_domain::MentionOf::Folder),
    })
}

async fn prepare(
    handle: &WorkspaceHandle,
    id: &ThreadId,
    text: &str,
    attachments: Vec<kg_domain::Attachment>,
    support: FileSupport,
) -> Result<Prepared> {
    let folder = handle.database()?;
    let folder = folder.ready_environment(id).await?.path;
    let data_dir = handle.update(|workspace, _| workspace.data_dir().to_path_buf())?;
    let thread = id.clone();
    let text = text.to_owned();
    let runtime = handle.runtime()?;
    runtime
        .spawn_blocking(move || {
            attach::prepare(&thread, text, attachments, support, &folder, &data_dir)
        })
        .await
        .map_err(OpError::Invalid)
}

fn checked_files(
    handle: &WorkspaceHandle,
    id: &ThreadId,
    attachments: &[kg_domain::Attachment],
) -> Result<Option<FileSupport>> {
    if attachments
        .iter()
        .all(|attachment| matches!(attachment, kg_domain::Attachment::Mention { .. }))
    {
        return Ok(None);
    }
    let support = handle
        .update(|workspace, _| {
            workspace
                .runs
                .get(id)
                .and_then(|run| run.acp.as_ref())
                .and_then(|acp| acp.files)
        })?
        .ok_or_else(|| {
            OpError::Invalid("the agent is still starting; try again in a moment".into())
        })?;
    attach::check(attachments, support).map_err(OpError::Invalid)?;
    Ok(Some(support))
}
