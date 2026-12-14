use std::time::{Duration, Instant};

use gpui_kit::{AppContext as _, AsyncApp, Entity, Task, WeakEntity};
use kg_domain::{
    Attachment, Conversation, Cursor, EventKind, ForkSource, Link, NoticeSeverity, OpError,
    OpResult, Role, ThreadId, ThreadStatus,
};

use crate::Thread;
use crate::host::database::Result;
use crate::thread::agent::Start;
use crate::thread::finish;
use crate::thread::halt::status;
use crate::thread::terminal::exit_end;
use crate::thread::turn_state::{Signal, Source};
use crate::workspace::closed;
use crate::{Workspace, thread::Raised};

mod attach;
mod client;
mod end;
#[cfg(any(test, feature = "test"))]
pub(crate) mod fake;
mod guard;
mod launch;
mod map;
mod mention;
mod option;
mod permission;
mod transport;

#[cfg(test)]
#[path = "acp_test.rs"]
mod tests;

use attach::Prepared;
use client::{AcpCommand, AcpEvent, FileSupport, Opening, Restored, SessionSupport};
use end::{turn_done, withdraw_questions};
pub(crate) use option::last_options;
use option::{agent_options, carried, kept, mode_name, settled};

const NO_AGENT: &str = "the agent is not running; start the thread again";
const NOT_A_TERMINAL: &str =
    "this is an ACP thread, not a terminal; read the transcript with kg thread events";
const NOT_RESTORED: &str =
    "This is a new chat with the agent; the earlier conversation is not restored.";
const REWOUND: &str = "This conversation was rewound to before this message; files the removed replies changed are still in the folder.";

fn edit_lead(edit: &Edit) -> String {
    if edit.history.trim().is_empty() {
        REWOUND.to_owned()
    } else {
        format!("{}\n\n{REWOUND}", edit.history.trim())
    }
}

async fn fallback_history(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    cx: &mut AsyncApp,
) -> Result<Option<String>> {
    let database = crate::workspace::database(this, cx)?;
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
        EventKind::Notice { text, .. } => super::fork::is_fallback_notice(text),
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
        EventKind::Notice { text, .. } if super::fork::is_fallback_notice(text) => Some(event.seq),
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
    let history = super::fork::bounded_history(prior);
    if history.is_empty() {
        return Ok(None);
    }
    Ok(Some(history))
}

pub(crate) enum Open {
    Stored,
    Edit(Edit),
}

pub(crate) enum EditOutcome {
    Opened,
    FailedBeforeRewind(String),
    FailedAfterRewind(String),
}

pub(crate) struct Edit {
    pub(crate) source: Conversation,
    pub(crate) cursor: Option<Cursor>,
    pub(crate) history: String,
    pub(crate) seq: u64,
    pub(crate) text: String,
    pub(crate) attachments: Vec<Attachment>,
    pub(crate) opened: async_channel::Sender<EditOutcome>,
}

pub(crate) struct Acp {
    commands: async_channel::Sender<AcpCommand>,
    pub(super) raised: Vec<Raised>,
    // The capabilities the agent advertised, once its session opened: before that nothing is
    // known, and a prompt with files waits rather than claiming the agent cannot take them.
    files: Option<FileSupport>,
    // The session's request carried the note; before it opens, the `kg mcp` server keeps it.
    pub(crate) note: bool,
    edit: Option<Edit>,
    placed: std::collections::HashMap<String, u64>,
    prompted: Option<u64>,
    unplaced: Option<map::Cursor>,
    _connection: Task<()>,
}

impl Acp {
    fn send(&self, command: AcpCommand) -> bool {
        self.commands.try_send(command).is_ok()
    }

    pub(super) fn editing(&self) -> bool {
        self.edit.is_some()
    }

    #[cfg(test)]
    pub(crate) fn close(&self) {
        self.commands.close();
    }
}

pub(super) async fn start(
    this: &WeakEntity<Workspace>,
    thread: &Entity<Thread>,
    start: Start,
    open: Open,
    cx: &mut AsyncApp,
) -> Result<()> {
    let record = thread.read_with(cx, |thread, _| thread.record.clone());
    let folder = crate::thread::thread_folder(this, thread, cx)?;
    crate::workspace::hold(this, crate::workspace::Hold::Start, cx).await;
    // Taken before the program starts, so what it begins in that moment counts as after the start.
    let at = crate::workspace::time(this, cx)?;
    let (conversation, fork_from) = stored(this, &record.id, cx).await?;
    let (opening, edit) = match open {
        Open::Stored => (
            match (conversation, fork_from) {
                (Some(conversation), _) => Opening::Load(conversation),
                (None, Some(from)) => Opening::Fork {
                    source: from.conversation,
                    cursor: from.cursor,
                },
                (None, None) => Opening::New,
            },
            None,
        ),
        Open::Edit(edit) => (
            match &edit.cursor {
                Some(cursor) => Opening::Fork {
                    source: edit.source.clone(),
                    cursor: Some(cursor.clone()),
                },
                None => Opening::New,
            },
            Some(edit),
        ),
    };
    let launch = match launch::launch(this, &record, &folder, start, opening, cx).await {
        Ok(launch) => launch,
        Err(error) => {
            if let Some(edit) = edit {
                let _ = edit
                    .opened
                    .send(EditOutcome::FailedBeforeRewind(error.to_string()))
                    .await;
                return Ok(());
            }
            return crate::thread::record_start_failure(this, thread, error, cx).await;
        }
    };
    let (events, received) = async_channel::unbounded();
    let (commands, sent) = async_channel::unbounded();
    let executor = cx.background_executor().clone();
    let connection = cx.background_spawn(client::run(launch, executor, events, sent));
    let id = record.id.clone();
    let again = matches!(start, Start::Again);
    let consumer = {
        let this = this.clone();
        cx.spawn(async move |cx| {
            consume(&this, id, at, again, received, cx).await;
        })
    };
    this.update(cx, |workspace, cx| {
        crate::thread::terminal::begin_run(workspace, &record.id, Source::Acp, cx);
        let run = workspace.run_mut(&record.id);
        run.acp = Some(Acp {
            commands,
            raised: Vec::new(),
            files: None,
            note: false,
            edit,
            placed: std::collections::HashMap::new(),
            prompted: None,
            unplaced: None,
            _connection: connection,
        });
        run.acp_task = Some(consumer);
    })
    .map_err(closed)?;
    Ok(())
}

async fn stored(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    cx: &mut AsyncApp,
) -> Result<(Option<Conversation>, Option<ForkSource>)> {
    let database = crate::workspace::database(this, cx)?;
    let id = id.clone();
    database
        .call(move |store| Ok((store.conversation(&id)?, store.fork_from(&id)?)))
        .await
}

pub(super) async fn option(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    option: &str,
    value: &str,
    requester: Option<crate::Requester>,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    if !running(this, id, cx)? {
        return Err(OpError::Failed("the agent is not running".into()));
    }
    let offered = last_options(this, id, cx).await?;
    let chosen = offered
        .iter()
        .find(|offered| offered.id == option)
        .ok_or_else(|| OpError::Invalid(format!("the agent offers no option {option}")))?;
    if !chosen.offers(value) {
        return Err(OpError::Invalid(format!(
            "the agent offers no {value} for {option}"
        )));
    }
    if chosen.value == value {
        return Ok(OpResult::Done);
    }
    if requester.is_some() && chosen.is_mode() {
        let offered_name = chosen
            .values
            .iter()
            .find(|offered| offered.value == value)
            .map_or(value, |offered| offered.name.as_str());
        if kg_domain::ModeRisk::of(value, offered_name) {
            crate::workspace::approve(
                Some(id.clone()),
                requester,
                format!("Switch mode to “{offered_name}”?"),
                "Switch mode",
                cx,
            )
            .await?;
            if !running(this, id, cx)? {
                return Err(OpError::Failed("the agent is not running".into()));
            }
        }
    }
    send(
        this,
        id,
        AcpCommand::SetOption {
            option: option.to_owned(),
            value: value.to_owned(),
        },
        cx,
    )?;
    Ok(OpResult::Done)
}

async fn consume(
    this: &WeakEntity<Workspace>,
    id: ThreadId,
    at: kg_domain::Timestamp,
    again: bool,
    events: async_channel::Receiver<AcpEvent>,
    cx: &mut AsyncApp,
) {
    let executor = cx.background_executor().clone();
    let mut pending = None;
    let mut thoughts = ThoughtBatcher::new();
    loop {
        let event = match pending.take() {
            Some(event) => event,
            None => match thoughts.waits(executor.now()) {
                Some(wait) => {
                    let receive = Box::pin(events.recv());
                    let timeout = Box::pin(executor.timer(wait));
                    match futures::future::select(receive, timeout).await {
                        futures::future::Either::Left((received, _)) => match received {
                            Ok(event) => event,
                            Err(_) => break,
                        },
                        futures::future::Either::Right(_) => {
                            flush_thoughts(this, &id, thoughts.take_buffered(), again, at, cx)
                                .await;
                            continue;
                        }
                    }
                }
                None => match events.recv().await {
                    Ok(event) => event,
                    Err(_) => break,
                },
            },
        };
        let event = match event {
            AcpEvent::Chunk {
                thought: true,
                text,
                message_id,
            } => {
                let writes = thoughts.push(message_id, text, executor.now());
                flush_thoughts(this, &id, writes, again, at, cx).await;
                continue;
            }
            AcpEvent::Chunk {
                thought: false,
                text,
                message_id,
            } => {
                flush_thoughts(this, &id, thoughts.end(), again, at, cx).await;
                AcpEvent::Chunk {
                    thought: false,
                    text: joined(text, message_id.as_deref(), &events, &mut pending),
                    message_id,
                }
            }
            other => {
                flush_thoughts(this, &id, thoughts.end(), again, at, cx).await;
                other
            }
        };
        let outcome = record(this, &id, event, again, at, cx).await;
        if let Err(error) = outcome {
            eprintln!("kg: could not record what the agent said: {error}");
        }
    }
    flush_thoughts(this, &id, thoughts.end(), again, at, cx).await;
}

const THOUGHT_FLUSH_AFTER: Duration = Duration::from_millis(1500);
const THOUGHT_FLUSH_BYTES: usize = 4096;

struct ThoughtBatcher {
    active: Option<ActiveThought>,
}

struct ActiveThought {
    id: Option<String>,
    buffered: String,
    since: Option<Instant>,
}

impl ThoughtBatcher {
    fn new() -> Self {
        Self { active: None }
    }

    fn push(
        &mut self,
        message_id: Option<String>,
        text: String,
        now: Instant,
    ) -> Vec<(Option<String>, String)> {
        if let Some(held) = self.active.as_mut()
            && held.id == message_id
        {
            held.buffered.push_str(&text);
            let since = held.since.get_or_insert(now);
            if held.buffered.len() >= THOUGHT_FLUSH_BYTES
                || now.saturating_duration_since(*since) >= THOUGHT_FLUSH_AFTER
            {
                let buffered = std::mem::take(&mut held.buffered);
                held.since = None;
                return vec![(held.id.clone(), buffered)];
            }
            return Vec::new();
        }
        let mut writes = self.take_buffered();
        writes.push((message_id.clone(), text));
        self.active = Some(ActiveThought {
            id: message_id,
            buffered: String::new(),
            since: None,
        });
        writes
    }

    fn waits(&self, now: Instant) -> Option<Duration> {
        let held = self.active.as_ref()?;
        if held.buffered.is_empty() {
            return None;
        }
        let since = held.since?;
        let held_for = now.saturating_duration_since(since);
        Some(THOUGHT_FLUSH_AFTER.saturating_sub(held_for))
    }

    fn take_buffered(&mut self) -> Vec<(Option<String>, String)> {
        match self.active.as_mut() {
            Some(held) if !held.buffered.is_empty() => {
                let buffered = std::mem::take(&mut held.buffered);
                held.since = None;
                vec![(held.id.clone(), buffered)]
            }
            _ => Vec::new(),
        }
    }

    fn end(&mut self) -> Vec<(Option<String>, String)> {
        let writes = self.take_buffered();
        self.active = None;
        writes
    }
}

async fn flush_thoughts(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    writes: Vec<(Option<String>, String)>,
    again: bool,
    at: kg_domain::Timestamp,
    cx: &mut AsyncApp,
) {
    for (message_id, text) in writes {
        let event = AcpEvent::Chunk {
            thought: true,
            text,
            message_id,
        };
        if let Err(error) = record(this, id, event, again, at, cx).await {
            eprintln!("kg: could not record what the agent said: {error}");
        }
    }
}

async fn record(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    event: AcpEvent,
    again: bool,
    at: kg_domain::Timestamp,
    cx: &mut AsyncApp,
) -> Result<()> {
    match event {
        AcpEvent::Session {
            id: session,
            restored,
            options,
            support,
            replay,
        } => {
            let opened = Opened {
                session,
                restored,
                options,
                replay,
            };
            session_opened(this, id, at, again, opened, support, cx).await
        }
        AcpEvent::Log(EventKind::Tool(call)) => tool_event(this, id, call, cx).await,
        AcpEvent::Log(kind) => Workspace::events(this, id.clone(), vec![kind], cx).await,
        AcpEvent::Chunk {
            thought: false,
            text,
            message_id,
        } => {
            let kinds = vec![EventKind::Message {
                role: Role::Agent,
                text,
                message_id,
                attachments: Vec::new(),
            }];
            Workspace::events(this, id.clone(), kinds, cx).await
        }
        AcpEvent::Chunk {
            thought: true,
            text,
            message_id,
        } => {
            let kinds = vec![EventKind::Thought { text, message_id }];
            Workspace::events(this, id.clone(), kinds, cx).await
        }
        AcpEvent::Permission {
            tool,
            options,
            answer,
        } => permission(this, id, tool, options, answer, cx).await,
        AcpEvent::TurnDone { outcome, error } => turn_done(this, id, outcome, error, cx).await,
        AcpEvent::Cursor(cursor) => cursor_event(this, id, cursor, cx).await,
        AcpEvent::Ended { exit, error } => {
            let edit = this
                .update(cx, |workspace, _| {
                    workspace
                        .runs
                        .get_mut(id)
                        .and_then(|run| run.acp.as_mut())
                        .and_then(|acp| acp.edit.take())
                })
                .map_err(|error| OpError::Invalid(error.to_string()))?;
            // The agent is gone: the next prompt starts it again rather than writing to a
            // connection that has ended.
            let cleared = this
                .update(cx, |workspace, _| workspace.run_mut(id).acp = None)
                .map_err(|error| OpError::Invalid(error.to_string()));
            if let Some(edit) = edit {
                let reason = error
                    .clone()
                    .unwrap_or_else(|| "the agent ended".to_owned());
                let _ = edit
                    .opened
                    .send(EditOutcome::FailedBeforeRewind(reason))
                    .await;
                return cleared;
            }
            let forked = {
                let database = crate::workspace::database(this, cx)?;
                let lookup = id.clone();
                database.call(move |store| store.fork_from(&lookup)).await?
            };
            let mut kinds = Vec::new();
            if let Some(_from) = forked {
                kinds.push(EventKind::Notice {
                    severity: NoticeSeverity::Info,
                    text: format!(
                        "The agent could not continue the conversation: {}.",
                        error.as_deref().unwrap_or("the agent ended")
                    ),
                });
            }
            let recorded = if kinds.is_empty() {
                Ok(())
            } else {
                Workspace::events(this, id.clone(), kinds, cx).await
            };
            let ended = finish::ended(this, id.clone(), exit_end(exit, error), cx)
                .await
                .map(|_| ());
            cleared.and(recorded).and(ended)
        }
    }
}

async fn align(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    replay: &client::Replay,
    cx: &mut AsyncApp,
) -> Result<()> {
    if replay.cursors.is_empty() {
        return Ok(());
    }
    let database = crate::workspace::database(this, cx)?;
    let lookup = id.clone();
    let rows: Vec<(u64, String)> = database
        .call(move |store| {
            let events = store.events(
                &lookup,
                kg_store::SeqRange::ALL,
                None,
                kg_domain::Order::Asc,
                Some("message"),
            )?;
            Ok(events
                .into_iter()
                .filter_map(|event| match event.kind {
                    EventKind::Message {
                        role: Role::User,
                        text,
                        ..
                    } => Some((event.seq, text)),
                    _ => None,
                })
                .collect())
        })
        .await?;
    if replay.messages.len() > rows.len() {
        return Ok(());
    }
    let offset = rows.len() - replay.messages.len();
    let aligned =
        replay
            .messages
            .iter()
            .zip(rows.iter().skip(offset))
            .all(|((_, replayed), (_, stored))| {
                stored.trim().is_empty() || replayed.trim().contains(stored.trim())
            });
    if !aligned {
        return Ok(());
    }
    let mut by_seq: std::collections::BTreeMap<u64, Cursor> = std::collections::BTreeMap::new();
    let mut placed: Vec<(String, u64)> = Vec::new();
    for cursor in &replay.cursors {
        let Some(at) = replay
            .messages
            .iter()
            .position(|(id, _)| id.as_deref() == Some(cursor.message.as_str()))
        else {
            return Ok(());
        };
        let seq = rows[offset + at].0;
        placed.push((cursor.message.clone(), seq));
        if cursor.fork {
            by_seq.insert(seq, cursor.point.clone());
        } else {
            by_seq.remove(&seq);
        }
    }
    let points: Vec<(u64, Cursor)> = by_seq.into_iter().collect();
    let lookup = id.clone();
    let conversation = database
        .call(move |store| store.conversation(&lookup))
        .await?;
    let Some(conversation) = conversation else {
        return Ok(());
    };
    let lookup = id.clone();
    database
        .call(move |store| store.replace_fork_points(&lookup, &conversation, &points))
        .await?;
    this.update(cx, |workspace, _| {
        if let Some(acp) = workspace.runs.get_mut(id).and_then(|run| run.acp.as_mut()) {
            for (message, seq) in placed {
                acp.placed.insert(message, seq);
            }
        }
    })
    .map_err(closed)?;
    Workspace::refresh(this, cx).await
}

async fn cursor_event(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    cursor: map::Cursor,
    cx: &mut AsyncApp,
) -> Result<()> {
    let placed = this
        .update(cx, |workspace, _| {
            workspace
                .runs
                .get(id)
                .and_then(|run| run.acp.as_ref())
                .and_then(|acp| acp.placed.get(&cursor.message).copied())
        })
        .map_err(closed)?;
    if let Some(seq) = placed {
        return place_cursor(this, id, seq, &cursor, cx).await;
    }
    let thread = crate::thread::thread(this, id, cx)?;
    if !thread.read_with(cx, |thread, _| thread.turn.open()) {
        return Ok(());
    }
    let prompted = this
        .update(cx, |workspace, _| {
            workspace
                .runs
                .get_mut(id)
                .and_then(|run| run.acp.as_mut())
                .and_then(|acp| acp.prompted.take())
        })
        .map_err(closed)?;
    match prompted {
        Some(seq) => {
            this.update(cx, |workspace, _| {
                if let Some(acp) = workspace.runs.get_mut(id).and_then(|run| run.acp.as_mut()) {
                    acp.placed.insert(cursor.message.clone(), seq);
                }
            })
            .map_err(closed)?;
            place_cursor(this, id, seq, &cursor, cx).await
        }
        None => this
            .update(cx, |workspace, _| {
                if let Some(acp) = workspace.runs.get_mut(id).and_then(|run| run.acp.as_mut()) {
                    acp.unplaced = Some(cursor);
                }
            })
            .map_err(closed),
    }
}

async fn place_cursor(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    seq: u64,
    cursor: &map::Cursor,
    cx: &mut AsyncApp,
) -> Result<()> {
    let database = crate::workspace::database(this, cx)?;
    let lookup = id.clone();
    let conversation = database
        .call(move |store| store.conversation(&lookup))
        .await?;
    let Some(conversation) = conversation else {
        return Ok(());
    };
    let lookup = id.clone();
    let point = cursor.point.clone();
    let fork = cursor.fork;
    database
        .call(move |store| {
            if fork {
                store.put_fork_point(&lookup, seq, &conversation, &point)
            } else {
                store.drop_fork_point(&lookup, seq)
            }
        })
        .await?;
    Workspace::refresh(this, cx).await
}

// A session's open is also where a message held while the agent was away goes.
async fn session_opened(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    at: kg_domain::Timestamp,
    again: bool,
    opened: Opened,
    support: SessionSupport,
    cx: &mut AsyncApp,
) -> Result<()> {
    let edit = this
        .update(cx, |workspace, _| {
            workspace
                .runs
                .get_mut(id)
                .and_then(|run| run.acp.as_mut())
                .and_then(|acp| {
                    acp.files = Some(support.files);
                    acp.note = support.note;
                    acp.edit.take()
                })
        })
        .map_err(closed)?;
    if let Some(edit) = &edit {
        Workspace::events(
            this,
            id.clone(),
            vec![EventKind::Rewound {
                before_seq: edit.seq,
            }],
            cx,
        )
        .await?;
    }
    let Opened {
        session,
        restored,
        options,
        replay,
    } = opened;
    let named = named(
        this,
        id,
        at,
        again,
        Named {
            session,
            restored: &restored,
            options: &options,
            seeded: edit.as_ref().is_some_and(|edit| edit.cursor.is_none()),
        },
        cx,
    )
    .await;
    if let Err(error) = named {
        if let Some(edit) = edit {
            let _ = edit
                .opened
                .send(EditOutcome::FailedBeforeRewind(error.to_string()))
                .await;
        }
        return Err(error);
    }
    let database = crate::workspace::database(this, cx)?;
    let lookup = id.clone();
    database
        .call(move |store| store.set_forks(&lookup, support.forks))
        .await?;
    Workspace::refresh(this, cx).await?;
    align(this, id, &replay, cx).await?;
    let Some(edit) = edit else {
        super::queue::drain(this, id, cx).await;
        return Ok(());
    };
    let lead = edit_lead(&edit);
    let result = send_turn(
        this,
        id,
        &edit.text,
        edit.attachments,
        Some(&lead),
        true,
        cx,
    )
    .await;
    super::queue::release(this, id, cx);
    match result {
        Ok(_) => {
            let _ = edit.opened.send(EditOutcome::Opened).await;
            Ok(())
        }
        Err(error) => {
            let _ = edit
                .opened
                .send(EditOutcome::FailedAfterRewind(error.to_string()))
                .await;
            Err(error)
        }
    }
}

// A burst for one message is one write and one event row; anything else stays queued.
fn joined(
    mut text: String,
    message_id: Option<&str>,
    events: &async_channel::Receiver<AcpEvent>,
    pending: &mut Option<AcpEvent>,
) -> String {
    loop {
        match events.try_recv() {
            Ok(AcpEvent::Chunk {
                thought: same_kind,
                text: more,
                message_id: same,
            }) => {
                if same_kind || same.as_deref() != message_id {
                    *pending = Some(AcpEvent::Chunk {
                        thought: same_kind,
                        text: more,
                        message_id: same,
                    });
                    break;
                }
                text.push_str(&more);
            }
            Ok(other) => {
                *pending = Some(other);
                break;
            }
            Err(_) => break,
        }
    }
    text
}

async fn tool_event(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    call: kg_domain::ToolCall,
    cx: &mut AsyncApp,
) -> Result<()> {
    Workspace::events(this, id.clone(), vec![EventKind::Tool(call)], cx).await
}

async fn permission(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    mut call: kg_domain::ToolCall,
    options: Vec<kg_domain::InteractionOption>,
    answer: async_channel::Sender<crate::workspace::Reply>,
    cx: &mut AsyncApp,
) -> Result<()> {
    let thread = crate::thread::thread(this, id, cx)?;
    let (provider, record) = thread.read_with(cx, |thread, _| {
        (
            kg_domain::program_label(&thread.record.provider).clone(),
            thread.record.clone(),
        )
    });
    let is_automation = {
        let database = crate::workspace::database(this, cx)?;
        let lookup = id.clone();
        database
            .call(move |store| store.is_automation_thread(&lookup))
            .await?
    };
    if record.visibility == kg_domain::Visibility::Hidden || is_automation {
        let folder = crate::thread::thread_folder(this, &thread, cx).ok();
        if let Some(folder) = folder.as_deref()
            && unattended_read_allowed(&call, folder)
            && let Some(allow) = options
                .iter()
                .find(|option| option.role == Some(kg_domain::OptionRole::Primary))
        {
            let _ = answer.try_send(crate::workspace::Reply {
                option: allow.id.clone(),
                fields: std::collections::BTreeMap::new(),
            });
            call.status = Some(kg_domain::ToolStatus::InProgress);
            return tool_event(this, id, call, cx).await;
        }
        drop(answer);
        call.status = Some(kg_domain::ToolStatus::Failed);
        return tool_event(this, id, call, cx).await;
    }
    let title = format!("{provider} wants to {}", map::phrase(call.kind));
    let asked = crate::thread::Question {
        title,
        detail: map::detail(&call),
        options,
        fields: None,
        other: false,
    };
    let raised = crate::thread::raise(this, &thread, asked, answer, true, cx).await;
    let approval = match raised {
        Ok(raised) => {
            let asked = raised.id.clone();
            // The connection keeps what it asked, so Cancel and the end of the turn take back
            // only its own questions. A connection that is already gone leaves the question to
            // the end that settles the thread; when that end has already run, the card stays
            // until the next Stop or a restart.
            this.update(cx, |workspace, _| {
                let acp = workspace.runs.get_mut(id)?.acp.as_mut()?;
                acp.raised.push(raised);
                Some(asked)
            })
            .map_err(closed)?
        }
        Err(error) => {
            eprintln!("kg: could not ask about the agent's tool call: {error}");
            None
        }
    };
    call.status = Some(kg_domain::ToolStatus::Pending);
    call.approval = approval;
    tool_event(this, id, call, cx).await
}

fn unattended_read_allowed(call: &kg_domain::ToolCall, folder: &std::path::Path) -> bool {
    if !matches!(
        call.kind,
        Some(kg_domain::ToolKind::Read | kg_domain::ToolKind::Search)
    ) || call.locations.is_empty()
    {
        return false;
    }
    let Ok(root) = dunce::canonicalize(folder) else {
        return false;
    };
    call.locations.iter().all(|location| {
        let candidate = std::path::Path::new(&location.path);
        let resolved = if candidate.is_absolute() {
            candidate.to_path_buf()
        } else {
            root.join(candidate)
        };
        let Ok(canonical) = dunce::canonicalize(&resolved) else {
            return false;
        };
        canonical.starts_with(&root)
    })
}

async fn initial_options(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    thread: &Entity<Thread>,
    options: &[kg_domain::ThreadOption],
    again: bool,
    cx: &mut AsyncApp,
) -> Result<Vec<(String, String)>> {
    if again {
        return Ok(kept(&last_options(this, id, cx).await?, options));
    }
    let (provider, parent_id) = thread.read_with(cx, |thread, _| {
        (
            thread.record().provider.clone(),
            thread.record().parent_thread_id.clone(),
        )
    });
    let mut parent_id = parent_id;
    if parent_id.is_none() {
        let database = crate::workspace::database(this, cx)?;
        let lookup = id.clone();
        parent_id = database
            .call(move |store| store.fork_from(&lookup))
            .await?
            .map(|from| from.thread);
    }
    let parent_options = match parent_id {
        Some(parent_id) => last_options(this, &parent_id, cx).await?,
        None => Vec::new(),
    };
    let mut asked = if parent_options.is_empty() {
        carried(&agent_options(this, provider, cx).await?, options)
    } else {
        carried(&parent_options, options)
    };
    let has_mode = asked.iter().any(|(id, _)| {
        options
            .iter()
            .find(|option| &option.id == id)
            .is_some_and(kg_domain::ThreadOption::is_mode)
    });
    if !has_mode {
        let database = crate::workspace::database(this, cx)?;
        let preferred = database
            .call(|store| store.setting(kg_domain::prefs::DEFAULT_ACP_MODE))
            .await?;
        if let Some(preferred) = preferred.as_ref().and_then(serde_json::Value::as_str)
            && let Some(chosen) = option::default_mode(options, preferred)
        {
            asked.push(chosen);
        }
    }
    Ok(asked)
}

struct Opened {
    session: String,
    restored: Restored,
    options: Vec<kg_domain::ThreadOption>,
    replay: client::Replay,
}

struct Named<'a> {
    session: String,
    restored: &'a Restored,
    options: &'a [kg_domain::ThreadOption],
    seeded: bool,
}

async fn named(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    at: kg_domain::Timestamp,
    again: bool,
    opened: Named<'_>,
    cx: &mut AsyncApp,
) -> Result<()> {
    let Named {
        session,
        restored,
        options,
        seeded,
    } = opened;
    let thread = crate::thread::thread(this, id, cx)?;
    Workspace::events_at(this, id.clone(), at, vec![EventKind::Started], cx).await?;
    status(this, &thread, ThreadStatus::Active, cx).await?;
    // A fresh session starts on the model, effort, and non-risky mode the parent or agent last
    // used. Start again asks for what this thread recorded, which includes the mode.
    let asked = initial_options(this, id, &thread, options, again, cx).await?;
    if !options.is_empty() {
        let kinds = vec![EventKind::Options {
            options: options.to_vec(),
        }];
        Workspace::events(this, id.clone(), kinds, cx).await?;
    }
    // The log keeps the person's last choice; a fresh session comes back in the agent's own first
    // mode, so Start again asks for what the thread already recorded, and names the mode it brings
    // back.
    for (option, value) in asked {
        if settled(options, &option, &value) {
            continue;
        }
        let named = mode_name(options, &option, &value);
        let _ = send(this, id, AcpCommand::SetOption { option, value }, cx);
        if let Some(name) = named {
            notice(this, id, &format!("Mode restored: {name}"), cx).await?;
        }
    }
    let database = crate::workspace::database(this, cx)?;
    let conversation = match session.parse::<Conversation>() {
        Ok(conversation) => conversation,
        Err(error) => {
            let kinds = vec![EventKind::Notice {
                severity: NoticeSeverity::Warning,
                text: format!("the agent named a session kagan cannot store: {error}"),
            }];
            return Workspace::events(this, id.clone(), kinds, cx).await;
        }
    };
    let thread_id = id.clone();
    let previous = database
        .call({
            let thread_id = thread_id.clone();
            move |store| store.conversation(&thread_id)
        })
        .await?;
    let claimed = conversation.clone();
    // One claim for both starts: an id another thread holds is never stored, and a late answer
    // from a start the thread has left is not stored either.
    let saved = database
        .call(move |store| store.claim_conversation(&thread_id, &claimed, previous, at))
        .await?;
    if !saved {
        let kinds = vec![EventKind::Notice {
            severity: NoticeSeverity::Warning,
            text: "the agent named a session another thread holds, so kagan did not store it"
                .into(),
        }];
        Workspace::events(this, id.clone(), kinds, cx).await?;
    }
    match restored {
        Restored::Loaded | Restored::Forked => Ok(()),
        Restored::New if !again || seeded => Ok(()),
        Restored::New => notice(this, id, NOT_RESTORED, cx).await,
        Restored::Refused(error) => {
            let text = format!(
                "the agent could not load the earlier conversation, so this is a new chat: {error}"
            );
            notice(this, id, &text, cx).await
        }
    }
}

async fn notice(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    text: &str,
    cx: &mut AsyncApp,
) -> Result<()> {
    let kinds = vec![EventKind::Notice {
        severity: NoticeSeverity::Info,
        text: text.to_owned(),
    }];
    Workspace::events(this, id.clone(), kinds, cx).await
}

pub(super) async fn prompt(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    text: &str,
    attachments: Vec<kg_domain::Attachment>,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let thread = crate::thread::thread(this, id, cx)?;
    if !running(this, id, cx)? {
        return Err(OpError::Invalid(NO_AGENT.into()));
    }
    if text.trim().is_empty() && attachments.is_empty() {
        return Err(OpError::Invalid("type a prompt".into()));
    }
    // The session's open names what the agent takes. Before it, a prompt with files says so
    // rather than claiming a capability the agent has not spoken about yet.
    let support = files(this, id, cx)?;
    let needs_files = attachments
        .iter()
        .any(|attachment| !matches!(attachment, kg_domain::Attachment::Mention { .. }));
    if needs_files {
        let support = support.ok_or_else(|| {
            OpError::Invalid("the agent is still starting; try again in a moment".into())
        })?;
        attach::check(&attachments, support).map_err(OpError::Invalid)?;
    }
    if thread.read_with(cx, |thread, _| thread.turn.open()) || super::queue::draining(this, id, cx)
    {
        // One prompt runs at a time: a message sent while it does waits its turn (decision 300).
        return super::queue::send(this, id, text.to_owned(), attachments, cx).await;
    }
    let seeded = fallback_history(this, id, cx).await?;
    match seeded {
        Some(history) => send_turn(this, id, text, attachments, Some(&history), false, cx).await,
        None => send_turn(this, id, text, attachments, None, false, cx).await,
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "one send path for a fresh prompt and an edit rerun; the lead line and the held bypass are modes of that send"
)]
async fn send_turn(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    text: &str,
    attachments: Vec<kg_domain::Attachment>,
    lead: Option<&str>,
    held: bool,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let thread = crate::thread::thread(this, id, cx)?;
    let support = files(this, id, cx)?;
    let needs_files = attachments
        .iter()
        .any(|attachment| !matches!(attachment, kg_domain::Attachment::Mention { .. }));
    if needs_files {
        let support = support.ok_or_else(|| {
            OpError::Invalid("the agent is still starting; try again in a moment".into())
        })?;
        attach::check(&attachments, support).map_err(OpError::Invalid)?;
    }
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
        Some(support) if needs_files => prepare(this, id, text, attachments, support, cx).await?,
        _ => attach::text_only(text.to_owned()),
    };
    // A turn that opened while the files were read takes this one as a waiting message too.
    if !held
        && (thread.read_with(cx, |thread, _| thread.turn.open())
            || super::queue::draining(this, id, cx))
    {
        let mut queued = prepared.stored;
        queued.extend(carried);
        return super::queue::send(this, id, text.to_owned(), queued, cx).await;
    }
    let folder = crate::thread::thread_folder(this, &thread, cx)?;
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
    if let Some(lead) = lead {
        blocks.insert(
            0,
            agent_client_protocol::v1::schema::ContentBlock::Text(
                agent_client_protocol::v1::schema::TextContent::new(lead.to_owned()),
            ),
        );
    }
    blocks.extend(mentions.iter().map(mention::Mention::block));
    stored.extend(mentions.iter().map(mention::Mention::attachment));
    if let Some(note) = mention::prompt_note(&mentions) {
        let mut done = false;
        for block in &mut blocks {
            if let agent_client_protocol::v1::schema::ContentBlock::Text(text_block) = block {
                text_block.text.push_str("\n\n");
                text_block.text.push_str(&note);
                done = true;
                break;
            }
        }
        if !done {
            blocks.push(agent_client_protocol::v1::schema::ContentBlock::Text(
                agent_client_protocol::v1::schema::TextContent::new(note),
            ));
        }
    }
    send(this, id, AcpCommand::Prompt(blocks), cx)?;
    let now = cx.background_executor().now();
    thread.update(cx, |thread, cx| {
        thread.turn.apply(Signal::Prompt, now);
        thread.busy = thread.turn.open();
        cx.notify();
    });
    this.update(cx, |workspace, _| {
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
            attachments: stored,
        },
        EventKind::TurnStarted,
    ];
    Workspace::events(this, id.clone(), kinds, cx).await?;
    let lookup = id.clone();
    let database = crate::workspace::database(this, cx)?;
    let seq = database
        .call(move |store| {
            let events = store.events(
                &lookup,
                kg_store::SeqRange::ALL,
                Some(1),
                kg_domain::Order::Desc,
                Some("message"),
            )?;
            Ok(events.into_iter().find_map(|event| match event.kind {
                EventKind::Message {
                    role: Role::User, ..
                } => Some(event.seq),
                _ => None,
            }))
        })
        .await?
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
    let folder = crate::workspace::database(this, cx)?;
    let folder = crate::thread::ready_environment(&folder, id).await?.path;
    let data_dir = this
        .update(cx, |workspace, _| workspace.data_dir().to_path_buf())
        .map_err(closed)?;
    let thread = id.clone();
    let text = text.to_owned();
    cx.background_spawn(async move {
        attach::prepare(&thread, text, attachments, support, &folder, &data_dir)
    })
    .await
    .map_err(OpError::Invalid)
}

fn files(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    cx: &mut AsyncApp,
) -> Result<Option<FileSupport>> {
    this.update(cx, |workspace, _| {
        workspace
            .runs
            .get(id)
            .and_then(|run| run.acp.as_ref())
            .and_then(|acp| acp.files)
    })
    .map_err(closed)
}

pub(super) async fn cancel(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let thread = crate::thread::thread(this, id, cx)?;
    if crate::thread::link(this, id, cx)? != Link::Acp {
        return Err(OpError::Invalid(
            "this is a terminal thread; stop it instead".into(),
        ));
    }
    if !thread.read_with(cx, |thread, _| thread.turn.open()) {
        return Err(OpError::Invalid("the agent is not answering".into()));
    }
    send(this, id, AcpCommand::Cancel, cx)?;
    // The agent's approval goes the moment the person cancels; the agent's own prompt response
    // would otherwise leave the card up. A question the agent raised through `kg thread ask` is
    // not this connection's, so it stays.
    withdraw_questions(this, id, cx).await?;
    Ok(OpResult::Done)
}

fn running(this: &WeakEntity<Workspace>, id: &ThreadId, cx: &mut AsyncApp) -> Result<bool> {
    this.update(cx, |workspace, _| {
        workspace.runs.get(id).is_some_and(|run| run.acp.is_some())
    })
    .map_err(closed)
}

fn send(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    command: AcpCommand,
    cx: &mut AsyncApp,
) -> Result<()> {
    let sent = this
        .update(cx, |workspace, _| {
            workspace
                .runs
                .get(id)
                .and_then(|run| run.acp.as_ref())
                .is_some_and(|acp| acp.send(command))
        })
        .map_err(closed)?;
    if sent {
        Ok(())
    } else {
        Err(OpError::Invalid(NO_AGENT.into()))
    }
}

pub(crate) fn not_a_terminal() -> OpError {
    OpError::Invalid(NOT_A_TERMINAL.into())
}
