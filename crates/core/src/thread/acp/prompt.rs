use gpui::{AsyncApp, Entity, WeakEntity};
use kg_domain::{EventKind, MessageOrigin, OpError, OpResult, Role, ThreadId};

use super::attach::{self, Prepared};
use super::client::{AcpCommand, FileSupport};
use super::cursor::place_cursor;
use super::mention;
use super::send::{NO_AGENT, running, send};
use super::wire;
use crate::host::database::Result;
use crate::thread::turn_state::Signal;
use crate::workspace::clock::closed;
use crate::workspace::core::Workspace;

async fn fallback_history(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    cx: &mut AsyncApp,
) -> Result<Option<String>> {
    let database = crate::workspace::clock::database(this, cx)?;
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
        EventKind::Notice { text, .. } => crate::thread::fork::is_fallback_notice(text),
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
        EventKind::Notice { text, .. } if crate::thread::fork::is_fallback_notice(text) => {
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
    let history = crate::thread::fork::bounded_history(prior);
    if history.is_empty() {
        return Ok(None);
    }
    Ok(Some(history))
}

pub(crate) async fn prompt(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    text: &str,
    attachments: Vec<kg_domain::Attachment>,
    origin: Option<MessageOrigin>,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let thread = crate::thread::lookup::thread(this, id, cx)?;
    if !running(this, id, cx)? {
        return Err(OpError::Invalid(NO_AGENT.into()));
    }
    if text.trim().is_empty() && attachments.is_empty() {
        return Err(OpError::Invalid("type a prompt".into()));
    }
    // The session's open names what the agent takes. Before it, a prompt with files says so
    // rather than claiming a capability the agent has not spoken about yet.
    checked_files(this, id, &attachments, cx)?;
    if thread.read_with(cx, |thread, _| thread.turn.open())
        || crate::thread::queue::draining(this, id, cx)
    {
        // One prompt runs at a time: a message sent while it does waits its turn.
        return crate::thread::queue::send(this, id, text.to_owned(), attachments, origin, cx)
            .await;
    }
    let seeded = fallback_history(this, id, cx).await?;
    match seeded {
        Some(history) => {
            send_turn(
                this,
                id,
                text,
                attachments,
                Opening::History(&history),
                origin,
                cx,
            )
            .await
        }
        None => send_turn(this, id, text, attachments, Opening::Fresh, origin, cx).await,
    }
}

pub(super) enum Opening<'a> {
    Fresh,
    History(&'a str),
    Edit(&'a str),
}

enum PreparedTurn {
    Queued(OpResult),
    Ready {
        thread: Entity<crate::workspace::entity::Thread>,
        attached: Vec<String>,
        prepared: Prepared,
    },
}

async fn prepare_turn(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    text: &str,
    attachments: Vec<kg_domain::Attachment>,
    opening: &Opening<'_>,
    origin: Option<MessageOrigin>,
    cx: &mut AsyncApp,
) -> Result<PreparedTurn> {
    let thread = crate::thread::lookup::thread(this, id, cx)?;
    let support = checked_files(this, id, &attachments, cx)?;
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
    let prepared = match support {
        Some(support) => prepare(this, id, text, attachments, support, cx).await?,
        None => attach::text_only(text.to_owned()),
    };
    // A turn that opened while the files were read takes this one as a waiting message too.
    if !matches!(opening, Opening::Edit(_))
        && (thread.read_with(cx, |thread, _| thread.turn.open())
            || crate::thread::queue::draining(this, id, cx))
    {
        let mut queued = prepared.stored;
        queued.extend(carried);
        let done =
            crate::thread::queue::send(this, id, text.to_owned(), queued, origin, cx).await?;
        return Ok(PreparedTurn::Queued(done));
    }
    Ok(PreparedTurn::Ready {
        thread,
        attached,
        prepared,
    })
}

pub(super) async fn send_turn(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    text: &str,
    attachments: Vec<kg_domain::Attachment>,
    opening: Opening<'_>,
    origin: Option<MessageOrigin>,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let (thread, attached, prepared) =
        match prepare_turn(this, id, text, attachments, &opening, origin.clone(), cx).await? {
            PreparedTurn::Queued(done) => return Ok(done),
            PreparedTurn::Ready {
                thread,
                attached,
                prepared,
            } => (thread, attached, prepared),
        };
    let folder = crate::thread::lookup::thread_folder(this, &thread, cx)?;
    let mut targets = mention::find(&folder, text);
    for id in &attached {
        if !targets.contains(&mention::Target::Thread(id.clone())) {
            targets.push(mention::Target::Thread(id.clone()));
        }
    }
    let mentions: Vec<mention::Mention> = targets
        .into_iter()
        .filter_map(|target| described(this, &folder, target, cx))
        .collect();
    // The send is synchronous, so a refused one leaves no message and no turn behind.
    let attach::Prepared {
        mut blocks,
        mut stored,
    } = prepared;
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
        let mut done = false;
        for block in &mut blocks {
            if let wire::ContentBlock::Text(text_block) = block {
                text_block.text.push_str("\n\n");
                text_block.text.push_str(&note);
                done = true;
                break;
            }
        }
        if !done {
            blocks.push(wire::ContentBlock::Text(wire::TextContent::new(note)));
        }
    }
    send(this, id, AcpCommand::Prompt(blocks), cx)?;
    let now = crate::workspace::clock::runtime(this, cx)?.now();
    thread.update(cx, |thread, cx| {
        thread.turn.apply(Signal::Prompt, now);
        thread.busy = thread.turn.open();
        cx.notify();
    });
    this.update(cx, |workspace, _| {
        workspace.watch.wake();
        if let Some(acp) = workspace.runs.get_mut(id).and_then(|run| run.acp.as_mut()) {
            acp.prompted = None;
        }
    })
    .map_err(closed)?;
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
    let at = crate::workspace::clock::time(this, cx)?;
    let seqs = Workspace::events_at(this, id.clone(), at, kinds, cx).await?;
    let seq = seqs
        .first()
        .copied()
        .ok_or_else(|| OpError::Failed("the message was not written".into()))?;
    let mut pending = None;
    this.update(cx, |workspace, _| {
        if let Some(acp) = workspace.runs.get_mut(id).and_then(|run| run.acp.as_mut()) {
            acp.prompted = Some(seq);
            if let Some(cursor) = acp.unplaced.take() {
                acp.placed.insert(cursor.message.clone(), seq);
                pending = Some(cursor);
            }
        }
    })
    .map_err(closed)?;
    if let Some(cursor) = pending {
        place_cursor(this, id, seq, &cursor, cx).await?;
    }
    Ok(OpResult::Done)
}

// What one named thing becomes on the wire: a file or folder is its own address, and a thread or
// project is its id plus the command that reads it, because the agent has no other way to open it.
fn described(
    this: &WeakEntity<Workspace>,
    folder: &std::path::Path,
    target: mention::Target,
    cx: &mut AsyncApp,
) -> Option<mention::Mention> {
    use mention::Target;
    match target {
        Target::File(path) => file(folder, &path, false),
        Target::Folder(path) => file(folder, &path, true),
        Target::Thread(id) => {
            let title = this
                .update(cx, |workspace, cx| {
                    workspace
                        .thread(&ThreadId(id.clone()))
                        .map(|thread| thread.read(cx).record().title.clone())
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
            let title = this
                .update(cx, |workspace, cx| {
                    workspace
                        .project(&kg_domain::ProjectId(id.clone()))
                        .map(|project| project.read(cx).record().name.clone())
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
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    text: &str,
    attachments: Vec<kg_domain::Attachment>,
    support: FileSupport,
    cx: &mut AsyncApp,
) -> Result<Prepared> {
    let folder = crate::workspace::clock::database(this, cx)?;
    let folder = crate::host::database::ready_environment(&folder, id)
        .await?
        .path;
    let data_dir = this
        .update(cx, |workspace, _| workspace.data_dir().to_path_buf())
        .map_err(closed)?;
    let thread = id.clone();
    let text = text.to_owned();
    let runtime = crate::workspace::clock::runtime(this, cx)?;
    runtime
        .spawn_blocking(move || {
            attach::prepare(&thread, text, attachments, support, &folder, &data_dir)
        })
        .await
        .map_err(OpError::Invalid)
}

fn checked_files(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    attachments: &[kg_domain::Attachment],
    cx: &mut AsyncApp,
) -> Result<Option<FileSupport>> {
    if attachments
        .iter()
        .all(|attachment| matches!(attachment, kg_domain::Attachment::Mention { .. }))
    {
        return Ok(None);
    }
    let support = this
        .update(cx, |workspace, _| {
            workspace
                .runs
                .get(id)
                .and_then(|run| run.acp.as_ref())
                .and_then(|acp| acp.files)
        })
        .map_err(closed)?
        .ok_or_else(|| {
            OpError::Invalid("the agent is still starting; try again in a moment".into())
        })?;
    attach::check(attachments, support).map_err(OpError::Invalid)?;
    Ok(Some(support))
}
