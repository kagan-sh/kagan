use kg_domain::{EventKind, MessageOrigin, OpError, OpResult, Role, ThreadId};

use super::control::{NO_AGENT, ready, running, send};
use super::link::{AcpCommand, FileSupport};
use super::wire;
use crate::host::database::Result;
use crate::thread::turn_state::Signal;
use crate::workspace::WorkspaceHandle;
use attach::Prepared;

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

async fn send_order(
    handle: &WorkspaceHandle,
    id: &ThreadId,
) -> Result<tokio::sync::OwnedMutexGuard<()>> {
    let sends = handle.read_thread(id, |thread| thread.sends.clone())?;
    Ok(sends.lock_owned().await)
}

pub(crate) async fn prompt(
    handle: &WorkspaceHandle,
    id: &ThreadId,
    text: &str,
    attachments: Vec<kg_domain::Attachment>,
    origin: Option<MessageOrigin>,
) -> Result<OpResult> {
    let _order = send_order(handle, id).await?;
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
    let _order = send_order(handle, id).await?;
    check_prompt(handle, id, text, &attachments)?;
    send_message(handle, id, text, attachments, origin, OnBusy::Send).await
}

pub(crate) async fn prompt_idle_locked(
    handle: &WorkspaceHandle,
    id: &ThreadId,
    text: &str,
    origin: Option<MessageOrigin>,
    _order: tokio::sync::OwnedMutexGuard<()>,
) -> Result<OpResult> {
    send_message(handle, id, text, Vec::new(), origin, OnBusy::Send).await
}

pub(crate) fn check_prompt(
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
    let seqs = match handle.events_at(id.clone(), at, kinds).await {
        Ok(seqs) => seqs,
        Err(error) => {
            handle.update_thread(&thread, |thread| {
                thread.turn.apply(Signal::Ended, now);
                thread.busy = thread.turn.open();
            })?;
            let _ = handle.update(|workspace, _| workspace.watch.wake());
            return Err(error);
        }
    };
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

mod attach {
    use std::path::{Path, PathBuf};
    use std::time::{SystemTime, UNIX_EPOCH};

    use kg_domain::{ATTACHMENT_EMBED_MAX_BYTES, ATTACHMENT_MAX_BYTES, Attachment, ThreadId};

    use super::super::link::FileSupport;
    use super::super::wire::{
        ContentBlock, EmbeddedResource, EmbeddedResourceResource, ImageContent, ResourceLink,
        TextContent, TextResourceContents,
    };

    pub(super) struct Prepared {
        pub(super) blocks: Vec<ContentBlock>,
        pub(super) stored: Vec<Attachment>,
    }

    pub(super) fn check(attachments: &[Attachment], support: FileSupport) -> Result<(), String> {
        if support.images {
            return Ok(());
        }
        match attachments
            .iter()
            .find(|file| matches!(file, Attachment::Image { .. }))
        {
            Some(Attachment::Image { name, .. }) => Err(format!(
                "this agent cannot take images, so {name} was not sent; remove it, or use an agent that can"
            )),
            _ => Ok(()),
        }
    }

    pub(super) fn text_only(text: String) -> Prepared {
        let blocks = if text.is_empty() {
            Vec::new()
        } else {
            vec![ContentBlock::Text(TextContent::new(text))]
        };
        Prepared {
            blocks,
            stored: Vec::new(),
        }
    }

    pub(super) fn prepare(
        thread: &ThreadId,
        text: String,
        attachments: Vec<Attachment>,
        support: FileSupport,
        folder: &Path,
        data_dir: &Path,
    ) -> Result<Prepared, String> {
        let Prepared {
            mut blocks,
            mut stored,
        } = text_only(text);
        blocks.reserve(attachments.len());
        stored.reserve(attachments.len());
        let folder_dir = data_dir.join("attachments").join(&thread.0);
        let at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_millis());
        for (index, attachment) in attachments.into_iter().enumerate() {
            match attachment {
                Attachment::Mention { .. } => {}
                Attachment::Image {
                    name,
                    mime_type,
                    data,
                    uri,
                    ..
                } => {
                    let (block, kept) = prepare_image(
                        (name, mime_type, data, uri),
                        folder,
                        &folder_dir,
                        at,
                        index,
                    )?;
                    blocks.push(block);
                    stored.push(kept);
                }
                Attachment::File {
                    name,
                    uri,
                    mime_type,
                    ..
                } => {
                    let (block, kept) = prepare_file(
                        (name, uri, mime_type),
                        support,
                        folder,
                        &folder_dir,
                        at,
                        index,
                    )?;
                    blocks.push(block);
                    stored.push(kept);
                }
            }
        }
        Ok(Prepared { blocks, stored })
    }

    fn prepare_image(
        (name, mime_type, data, uri): (String, String, String, Option<String>),
        folder: &Path,
        dir: &Path,
        at: u128,
        index: usize,
    ) -> Result<(ContentBlock, Attachment), String> {
        let (copy, bytes, size) = if data.is_empty() {
            let source = resolve(
                uri.as_deref()
                    .ok_or_else(|| format!("{name} is not valid image data"))?,
                folder,
            );
            let (copy, copied) = copy_source(&source, dir, at, index, &name)?;
            let bytes = read_bounded(&copy, ATTACHMENT_MAX_BYTES, &name)?
                .ok_or_else(|| over_limit(&name))?;
            (copy, bytes, copied)
        } else {
            let bytes = kg_domain::base64::decode(&data)
                .map_err(|_| format!("{name} is not valid image data"))?;
            if bytes.len() as u64 > ATTACHMENT_MAX_BYTES {
                return Err(over_limit(&name));
            }
            let size = bytes.len() as u64;
            let copy = copy(dir, at, index, &name, &bytes)?;
            (copy, bytes, size)
        };
        let block = ContentBlock::Image(
            ImageContent::new(kg_domain::base64::encode(&bytes), mime_type.clone())
                .uri(file_uri(&copy)),
        );
        let kept = Attachment::Image {
            name,
            mime_type,
            data: String::new(),
            uri: Some(copy.display().to_string()),
            size,
        };
        Ok((block, kept))
    }

    fn prepare_file(
        (name, uri, mime): (String, String, Option<String>),
        support: FileSupport,
        folder: &Path,
        dir: &Path,
        at: u128,
        index: usize,
    ) -> Result<(ContentBlock, Attachment), String> {
        let source = resolve(&uri, folder);
        let (copy, size) = copy_source(&source, dir, at, index, &name)?;
        let link = file_uri(&copy);
        let block = if support.embedded && size <= ATTACHMENT_EMBED_MAX_BYTES {
            match read_bounded(&copy, size, &name)? {
                Some(bytes) => match text_of(&bytes) {
                    Some(text) => ContentBlock::Resource(EmbeddedResource::new(
                        EmbeddedResourceResource::TextResourceContents(
                            TextResourceContents::new(text, link.clone()).mime_type(mime.clone()),
                        ),
                    )),
                    None => resource_link(name.clone(), link, mime.clone(), size),
                },
                None => resource_link(name.clone(), link, mime.clone(), size),
            }
        } else {
            resource_link(name.clone(), link, mime.clone(), size)
        };
        let kept = Attachment::File {
            name,
            uri: copy.display().to_string(),
            mime_type: mime,
            size,
        };
        Ok((block, kept))
    }

    fn copy_source(
        source: &Path,
        dir: &Path,
        at: u128,
        index: usize,
        name: &str,
    ) -> Result<(PathBuf, u64), String> {
        let metadata = std::fs::metadata(source)
            .map_err(|error| format!("{name} could not be read: {error}"))?;
        if !metadata.is_file() {
            return Err(format!("{name} is not a file"));
        }
        if metadata.len() > ATTACHMENT_MAX_BYTES {
            return Err(over_limit(name));
        }
        let copy = claim(dir, at, index, name)?;
        let copied = match std::fs::copy(source, &copy) {
            Ok(copied) => copied,
            Err(error) => {
                remove_copy(&copy);
                return Err(format!("{name} could not be kept: {error}"));
            }
        };
        if copied > ATTACHMENT_MAX_BYTES {
            remove_copy(&copy);
            return Err(over_limit(name));
        }
        Ok((copy, copied))
    }

    fn remove_copy(copy: &Path) {
        if let Some(parent) = copy.parent() {
            _ = std::fs::remove_dir_all(parent);
        }
    }

    fn read_bounded(path: &Path, limit: u64, name: &str) -> Result<Option<Vec<u8>>, String> {
        use std::io::Read as _;

        let file = std::fs::File::open(path)
            .map_err(|error| format!("{name} could not be read: {error}"))?;
        let mut bytes = Vec::new();
        file.take(limit.saturating_add(1))
            .read_to_end(&mut bytes)
            .map_err(|error| format!("{name} could not be read: {error}"))?;
        Ok((bytes.len() as u64 <= limit).then_some(bytes))
    }

    fn resource_link(name: String, uri: String, mime: Option<String>, size: u64) -> ContentBlock {
        let mut link = ResourceLink::new(name, uri);
        link.mime_type = mime;
        link.size = Some(i64::try_from(size).unwrap_or(i64::MAX));
        ContentBlock::ResourceLink(link)
    }

    fn resolve(uri: &str, folder: &Path) -> PathBuf {
        let path = Path::new(uri);
        if path.is_absolute() {
            path.to_path_buf()
        } else {
            folder.join(path)
        }
    }

    fn over_limit(name: &str) -> String {
        format!(
            "{name} is over the {} MiB limit for one file",
            ATTACHMENT_MAX_BYTES >> 20
        )
    }

    fn claim(dir: &Path, at: u128, index: usize, name: &str) -> Result<PathBuf, String> {
        let name = Path::new(name)
            .file_name()
            .and_then(std::ffi::OsStr::to_str)
            .unwrap_or("file");
        std::fs::create_dir_all(dir).map_err(|error| format!("the attachment folder: {error}"))?;
        let mut folder = dir.join(format!("{at}-{index}"));
        let mut nth = 0;
        loop {
            match std::fs::create_dir(&folder) {
                Ok(()) => break,
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                    nth += 1;
                    folder = dir.join(format!("{at}-{index}-{nth}"));
                }
                Err(error) => return Err(format!("the attachment folder: {error}")),
            }
        }
        Ok(folder.join(name))
    }

    fn copy(
        dir: &Path,
        at: u128,
        index: usize,
        name: &str,
        bytes: &[u8],
    ) -> Result<PathBuf, String> {
        let path = claim(dir, at, index, name)?;
        if let Err(error) = std::fs::write(&path, bytes) {
            remove_copy(&path);
            return Err(format!("{name} could not be kept: {error}"));
        }
        Ok(path)
    }

    fn text_of(bytes: &[u8]) -> Option<&str> {
        let text = std::str::from_utf8(bytes).ok()?;
        let clean = text
            .chars()
            .all(|ch| !ch.is_control() || matches!(ch, '\n' | '\r' | '\t'));
        clean.then_some(text)
    }

    fn file_uri(path: &Path) -> String {
        use std::fmt::Write as _;

        let path = path.to_string_lossy().replace('\\', "/");
        let path = if let Some(share) = path.strip_prefix("//") {
            share.to_owned()
        } else if path.starts_with('/') {
            path
        } else {
            format!("/{path}")
        };
        let mut uri = String::from("file://");
        for byte in path.bytes() {
            if byte.is_ascii_alphanumeric()
                || matches!(byte, b'-' | b'.' | b'_' | b'~' | b'/' | b':')
            {
                uri.push(byte.into());
            } else {
                let _ = write!(uri, "%{byte:02X}");
            }
        }
        uri
    }

    #[cfg(test)]
    mod tests {
        use super::{copy, file_uri, prepare};
        use crate::thread::acp::link::FileSupport;
        use crate::thread::acp::wire::ContentBlock;
        use kg_domain::{Attachment, ThreadId};
        use std::path::Path;

        #[test]
        fn two_copies_from_one_millisecond_keep_their_own_bytes() {
            let dir = tempfile::tempdir().unwrap();
            let first = copy(dir.path(), 7, 0, "note.txt", b"one").unwrap();
            let second = copy(dir.path(), 7, 0, "note.txt", b"two").unwrap();
            assert_ne!(first, second, "a second prompt takes its own folder");
            assert_eq!(std::fs::read(&first).unwrap(), b"one");
            assert_eq!(std::fs::read(&second).unwrap(), b"two");
        }

        #[test]
        fn a_large_text_file_is_copied_and_linked_without_embedding() {
            let folder = tempfile::tempdir().unwrap();
            let data = tempfile::tempdir().unwrap();
            let source = folder.path().join("big.txt");
            let bytes = vec![b'a'; 2 * 1024 * 1024];
            std::fs::write(&source, &bytes).unwrap();
            let prepared = prepare(
                &ThreadId("thr_big".into()),
                String::new(),
                vec![Attachment::File {
                    name: "big.txt".into(),
                    uri: source.display().to_string(),
                    mime_type: Some("text/plain".into()),
                    size: bytes.len() as u64,
                }],
                FileSupport {
                    images: true,
                    embedded: true,
                },
                folder.path(),
                data.path(),
            )
            .unwrap();
            let ContentBlock::ResourceLink(link) = &prepared.blocks[0] else {
                panic!("a file over the embed cap stays a link");
            };
            assert_eq!(link.name, "big.txt");
            assert_eq!(
                link.size,
                Some(i64::try_from(bytes.len()).expect("a size that fits"))
            );
            let Attachment::File { uri, size, .. } = &prepared.stored[0] else {
                panic!("a file attachment");
            };
            assert_eq!(*size, bytes.len() as u64);
            assert_eq!(std::fs::read(uri).unwrap(), bytes);
        }

        #[test]
        fn a_uri_backed_image_is_copied_and_sent_without_inline_data() {
            let folder = tempfile::tempdir().unwrap();
            let data = tempfile::tempdir().unwrap();
            let source = folder.path().join("shot.png");
            let bytes = b"png bytes";
            std::fs::write(&source, bytes).unwrap();
            let prepared = prepare(
                &ThreadId("thr_img".into()),
                String::new(),
                vec![Attachment::Image {
                    name: "shot.png".into(),
                    mime_type: "image/png".into(),
                    data: String::new(),
                    uri: Some(source.display().to_string()),
                    size: bytes.len() as u64,
                }],
                FileSupport {
                    images: true,
                    embedded: false,
                },
                folder.path(),
                data.path(),
            )
            .unwrap();
            let ContentBlock::Image(image) = &prepared.blocks[0] else {
                panic!("an image attachment");
            };
            assert_eq!(image.data, kg_domain::base64::encode(bytes));
            assert_eq!(image.mime_type, "image/png");
            assert!(
                image
                    .uri
                    .as_deref()
                    .is_some_and(|uri| uri.starts_with("file://"))
            );
            let Attachment::Image {
                data, uri, size, ..
            } = &prepared.stored[0]
            else {
                panic!("a stored image");
            };
            assert!(data.is_empty());
            assert_eq!(*size, bytes.len() as u64);
            let copy = uri.as_deref().expect("the stored image keeps its copy");
            assert_eq!(std::fs::read(copy).unwrap(), bytes);
        }

        #[test]
        fn a_directory_is_refused_before_any_copy_is_made() {
            let folder = tempfile::tempdir().unwrap();
            let data = tempfile::tempdir().unwrap();
            let source = folder.path().join("folder");
            std::fs::create_dir(&source).unwrap();
            let refused = prepare(
                &ThreadId("thr_dir".into()),
                String::new(),
                vec![Attachment::File {
                    name: "folder".into(),
                    uri: source.display().to_string(),
                    mime_type: None,
                    size: 0,
                }],
                FileSupport {
                    images: true,
                    embedded: true,
                },
                folder.path(),
                data.path(),
            );
            assert!(
                refused.is_err_and(|error| error.contains("not a file")),
                "a folder is not a file to copy"
            );
            assert!(
                !data.path().join("attachments").exists(),
                "no attachment folder is left behind"
            );
        }

        #[test]
        fn a_windows_path_becomes_a_file_uri_an_agent_can_open() {
            assert_eq!(
                file_uri(Path::new(r"C:\Users\A B\shot.png")),
                "file:///C:/Users/A%20B/shot.png"
            );
        }

        #[test]
        fn a_unix_path_keeps_one_slash_after_the_scheme() {
            assert_eq!(
                file_uri(Path::new("/Users/me/a b.png")),
                "file:///Users/me/a%20b.png"
            );
        }

        #[test]
        fn a_share_path_keeps_two_slashes_after_the_scheme() {
            assert_eq!(
                file_uri(Path::new(r"\\server\share\a b.png")),
                "file://server/share/a%20b.png"
            );
        }
    }
}

mod mention {
    use std::path::{Component, Path};

    use kg_domain::{MentionOf, ThreadId};

    use super::super::wire::{ContentBlock, ResourceLink};

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub(super) enum Target {
        File(String),
        Folder(String),
        Thread(String),
        Project(String),
    }

    #[derive(Clone, Debug)]
    pub(super) struct Mention {
        pub(super) name: String,
        pub(super) title: String,
        pub(super) uri: String,
        pub(super) description: Option<String>,
        pub(super) of: Option<MentionOf>,
    }

    impl Mention {
        pub(super) fn block(&self) -> ContentBlock {
            ContentBlock::ResourceLink(
                ResourceLink::new(self.name.clone(), self.uri.clone())
                    .title(self.title.clone())
                    .description(self.description.clone()),
            )
        }

        pub(super) fn attachment(&self) -> kg_domain::Attachment {
            match self.of {
                None => kg_domain::Attachment::File {
                    name: self.title.clone(),
                    uri: self.uri.clone(),
                    mime_type: None,
                    size: 0,
                },
                Some(of) => kg_domain::Attachment::Mention {
                    of,
                    name: self.name.clone(),
                    uri: self.uri.clone(),
                },
            }
        }
    }

    pub(super) fn find(folder: &Path, text: &str) -> Vec<Target> {
        let mut found: Vec<Target> = Vec::new();
        let mut rest = text;
        while let Some(at) = rest.find('@') {
            let before = &rest[..at];
            let boundary = before
                .chars()
                .next_back()
                .is_none_or(|ch| ch.is_whitespace() || matches!(ch, '(' | '[' | '{'));
            rest = &rest[at + 1..];
            if !boundary {
                continue;
            }
            let Some((token, after)) = token(rest) else {
                continue;
            };
            rest = after;
            let Some(target) = resolve(folder, token) else {
                continue;
            };
            if !found.contains(&target) {
                found.push(target);
            }
        }
        for id in kg_domain::bare_ids(text) {
            let id = ThreadId(id);
            if !id.plain() {
                continue;
            }
            let target = Target::Thread(id.0.clone());
            if !found.contains(&target) {
                found.push(target);
            }
        }
        found
    }

    pub(super) fn prompt_note(mentions: &[Mention]) -> Option<String> {
        let mut lines = Vec::new();
        for mention in mentions {
            if mention.of != Some(kg_domain::MentionOf::Thread) {
                continue;
            }
            let Some(id) = mention.uri.strip_prefix("kg://thread/") else {
                continue;
            };
            lines.push(format!(
                "- \"{}\" ({id}) — read with `kg thread events {id} --json`",
                mention.name
            ));
        }
        (!lines.is_empty()).then(|| format!("Referenced threads:\n{}", lines.join("\n")))
    }

    fn token(text: &str) -> Option<(&str, &str)> {
        if let Some(quoted) = text.strip_prefix('"') {
            let end = quoted.find('"')?;
            return Some((&quoted[..end], &quoted[end + 1..]));
        }
        let end = text
            .char_indices()
            .find(|(_, ch)| ch.is_whitespace())
            .map_or(text.len(), |(index, _)| index);
        (end > 0).then(|| (&text[..end], &text[end..]))
    }

    fn resolve(folder: &Path, token: &str) -> Option<Target> {
        resolve_exact(folder, token).or_else(|| {
            let trimmed = token.trim_end_matches([',', '.', ';', ':', ')', ']', '}']);
            (trimmed != token)
                .then(|| resolve_exact(folder, trimmed))
                .flatten()
        })
    }

    fn resolve_exact(folder: &Path, token: &str) -> Option<Target> {
        if let Some(id) = token.strip_prefix("thread:") {
            return ThreadId(id.to_owned())
                .plain()
                .then(|| Target::Thread(id.into()));
        }
        if let Some(id) = token.strip_prefix("project:") {
            return plain(id).then(|| Target::Project(id.into()));
        }
        let path = Path::new(token);
        let inside = path
            .components()
            .all(|part| matches!(part, Component::Normal(_) | Component::CurDir));
        if !inside {
            return None;
        }
        let file = folder.join(path);
        let path = path.to_string_lossy().into_owned();
        if file.is_file() {
            Some(Target::File(path))
        } else if file.is_dir() {
            Some(Target::Folder(path))
        } else {
            None
        }
    }

    fn plain(id: &str) -> bool {
        !id.is_empty()
            && id
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')
    }

    #[cfg(test)]
    #[path = "mention_test.rs"]
    mod tests;
}

#[cfg(test)]
#[path = "prompt_test.rs"]
mod prompt_tests;
