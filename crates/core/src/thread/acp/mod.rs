use kg_domain::{Conversation, ForkSource, MessageOrigin, OpError, OpResult, ThreadId};

use crate::host::database::Result;
use crate::thread::conversation::Start;
use crate::thread::turn_state::Source;
use crate::workspace::WorkspaceHandle;

mod client;
mod consume;
mod launch;
mod map;
mod option;
mod prompt;
mod proto;
mod transport;
mod wire;

#[cfg(test)]
#[path = "acp_test.rs"]
mod tests;

pub(crate) use consume::ChunkStatus;
use consume::consume;
pub(super) use control::cancel;
use control::{running, send};
use event::AcpEvent;
use link::AcpCommand;
pub(crate) use link::{Acp, Edit, EditOutcome};
pub(crate) use option::last_options;
pub(super) use prompt::prompt;
pub(crate) use prompt::{check_prompt, prompt_idle_locked, queued_prompt};
use start::Opening;

const NOT_A_TERMINAL: &str =
    "this is an ACP thread, not a terminal; read the transcript with kg thread events";

pub(crate) enum Open {
    Stored,
    Edit(Edit),
}

pub(super) async fn start(
    handle: &WorkspaceHandle,
    id: &ThreadId,
    start: Start,
    open: Open,
    pinned: Vec<String>,
) -> Result<()> {
    let record = handle.read_thread(id, |thread| thread.record.clone())?;
    let folder = handle.thread_folder(id)?;
    let stops = match &open {
        Open::Stored => handle.update(|workspace, _| workspace.run_mut(id).stops)?,
        Open::Edit(edit) => edit.stops,
    };
    let wanted = |workspace: &mut crate::Workspace| {
        workspace
            .threads
            .get(id)
            .is_some_and(|thread| thread.record.status == kg_domain::ThreadStatus::Starting)
            && workspace.run_mut(id).stops == stops
    };
    handle.hold(crate::workspace::Hold::Start).await;
    // Taken before the program starts, so what it begins in that moment counts as after the start.
    let at = handle.time()?;
    let (opening, edit) = opening(handle, &record.id, open).await?;
    let launch = match launch::launch(handle, &record, &folder, start, opening, pinned).await {
        Ok(launch) => launch,
        Err(error) => {
            if !handle.update(|workspace, _| wanted(workspace))? {
                return Ok(());
            }
            if let Some(edit) = edit {
                let _ = edit
                    .opened
                    .send(EditOutcome::FailedBeforeRewind(error.to_string()))
                    .await;
                return Ok(());
            }
            return crate::thread::status::record_start_failure(handle, id, error).await;
        }
    };
    let (events, received) = async_channel::bounded::<AcpEvent>(transport::QUEUE_BACKLOG);
    let (commands, sent) = async_channel::unbounded();
    let (stop, stopping) = async_channel::bounded(1);
    let chunk_status = std::sync::Arc::new(ChunkStatus::default());
    let status = std::sync::Arc::clone(&chunk_status);
    let runtime = handle.runtime()?;
    let connection = {
        let run_runtime = runtime.clone();
        runtime.spawn(async move {
            client::run(launch, run_runtime, events, sent).await;
        })
    };
    let reader = record.id.clone();
    let again = matches!(start, Start::Again);
    let consumer = handle.spawn(move |handle| async move {
        consume(&handle, reader, at, again, received, stopping, status).await;
    });
    handle.update(|workspace, cx| {
        if !wanted(workspace) {
            return;
        }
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
            _stop: stop,
            _connection: connection,
        });
        run.acp_task = Some(consumer);
        run.chunk_status = Some(chunk_status);
    })?;
    Ok(())
}

async fn opening(
    handle: &WorkspaceHandle,
    id: &ThreadId,
    open: Open,
) -> Result<(Opening, Option<Edit>)> {
    let (conversation, fork_from) = stored(handle, id).await?;
    Ok(match open {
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
    })
}

async fn stored(
    handle: &WorkspaceHandle,
    id: &ThreadId,
) -> Result<(Option<Conversation>, Option<ForkSource>)> {
    let database = handle.database()?;
    let id = id.clone();
    database
        .call(move |store| Ok((store.conversation(&id)?, store.fork_from(&id)?)))
        .await
}

pub(super) async fn option(
    handle: &WorkspaceHandle,
    id: &ThreadId,
    option: &str,
    value: &str,
    requester: Option<crate::Requester>,
    origin: Option<MessageOrigin>,
) -> Result<OpResult> {
    if !running(handle, id)? {
        return Err(OpError::Failed("the agent is not running".into()));
    }
    let offered = last_options(handle, id).await?;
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
    if chosen.is_mode() {
        let offered_name = chosen
            .values
            .iter()
            .find(|offered| offered.value == value)
            .map_or(value, |offered| offered.name.as_str());
        if kg_domain::ModeRisk::of(value, offered_name) {
            if matches!(origin, Some(MessageOrigin::Plugin { .. })) {
                return Err(OpError::Invalid(format!(
                    "plugins cannot set the dangerous mode {value} for {option}"
                )));
            }
            if requester.is_some() {
                handle
                    .approve(
                        Some(id.clone()),
                        requester,
                        format!("Switch mode to “{offered_name}”?"),
                        "Switch mode",
                    )
                    .await?;
                if !running(handle, id)? {
                    return Err(OpError::Failed("the agent is not running".into()));
                }
            }
        }
    }
    send(
        handle,
        id,
        AcpCommand::SetOption {
            option: option.to_owned(),
            value: value.to_owned(),
        },
    )?;
    Ok(OpResult::Done)
}

pub(crate) fn not_a_terminal() -> OpError {
    OpError::Invalid(NOT_A_TERMINAL.into())
}

mod active {
    use futures::StreamExt as _;
    use futures::channel::mpsc;

    use super::proto::{Connection, RpcError, SessionEvent};
    use super::wire::ContentBlock;

    pub(super) struct Active<'a> {
        id: String,
        connection: &'a Connection,
        pub(super) events: &'a mut mpsc::UnboundedReceiver<SessionEvent>,
    }

    impl<'a> Active<'a> {
        pub(super) fn new(
            id: String,
            connection: &'a Connection,
            events: &'a mut mpsc::UnboundedReceiver<SessionEvent>,
        ) -> Self {
            Self {
                id,
                connection,
                events,
            }
        }

        pub(super) fn session_id(&self) -> &str {
            &self.id
        }

        pub(super) fn connection(&self) -> &Connection {
            self.connection
        }

        pub(super) fn send_prompt_blocks(&self, prompt: Vec<ContentBlock>) -> Result<(), RpcError> {
            self.connection.prompt(&self.id, prompt)
        }

        pub(super) async fn read_update(&mut self) -> Option<SessionEvent> {
            self.events.next().await
        }
    }
}

mod start {
    use std::ffi::OsString;
    use std::path::PathBuf;

    use super::wire::McpServerStdio;

    #[derive(Debug)]
    pub(super) enum Opening {
        New,
        Load(kg_domain::Conversation),
        Fork {
            source: kg_domain::Conversation,
            cursor: Option<kg_domain::Cursor>,
        },
    }

    #[derive(Debug)]
    pub(super) struct Session {
        pub(super) opening: Opening,
        pub(super) servers: Vec<McpServerStdio>,
        pub(super) note: Option<String>,
        pub(super) plugin: Option<PathBuf>,
        pub(super) allow_native_subagents: bool,
        pub(super) forwarded: crate::thread::AcpForwardedOptions,
        pub(super) pinned: Vec<String>,
    }

    pub(super) struct Launch {
        pub(super) program: PathBuf,
        pub(super) args: Vec<OsString>,
        pub(super) cwd: PathBuf,
        pub(super) env: Vec<(OsString, OsString)>,
        pub(super) session: Session,
        pub(super) cli: PathBuf,
    }
}

mod link {
    use kg_domain::{Attachment, Conversation, Cursor};

    use super::wire::ContentBlock;
    use crate::runtime::RuntimeTask;
    use crate::workspace::Raised;

    #[derive(Clone, Copy, Debug)]
    pub(super) struct FileSupport {
        pub(super) images: bool,
        pub(super) embedded: bool,
    }

    #[derive(Debug)]
    pub(super) enum AcpCommand {
        Prompt(Vec<ContentBlock>),
        Cancel,
        SetOption { option: String, value: String },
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
        pub(crate) stops: u64,
        pub(crate) rewound: std::sync::Arc<std::sync::atomic::AtomicBool>,
    }

    pub(crate) struct Acp {
        pub(super) commands: async_channel::Sender<AcpCommand>,
        pub(in crate::thread) raised: Vec<Raised>,
        pub(super) files: Option<FileSupport>,
        pub(crate) note: bool,
        pub(super) edit: Option<Edit>,
        pub(super) placed: std::collections::HashMap<String, u64>,
        pub(super) prompted: Option<u64>,
        pub(super) _stop: async_channel::Sender<()>,
        pub(super) _connection: RuntimeTask<()>,
    }

    impl Acp {
        pub(super) fn send(&self, command: AcpCommand) -> bool {
            self.commands.try_send(command).is_ok()
        }

        #[cfg(test)]
        pub(crate) fn close(&self) {
            self.commands.close();
        }
    }
}

mod control {
    use kg_domain::{Link, OpError, OpResult, ThreadId};

    use crate::host::database::Result;
    use crate::workspace::WorkspaceHandle;

    use super::link::AcpCommand;

    pub(super) const NO_AGENT: &str = "the agent is not running; start the thread again";

    pub(super) fn running(handle: &WorkspaceHandle, id: &ThreadId) -> Result<bool> {
        handle.update(|workspace, _| workspace.runs.get(id).is_some_and(|run| run.acp.is_some()))
    }

    pub(super) fn send(handle: &WorkspaceHandle, id: &ThreadId, command: AcpCommand) -> Result<()> {
        let sent = handle.update(|workspace, _| {
            workspace
                .runs
                .get(id)
                .and_then(|run| run.acp.as_ref())
                .is_some_and(|acp| acp.send(command))
        })?;
        if sent {
            Ok(())
        } else {
            Err(OpError::Invalid(NO_AGENT.into()))
        }
    }

    pub(super) fn ready(handle: &WorkspaceHandle, id: &ThreadId) -> Result<()> {
        let open = handle.update(|workspace, _| {
            workspace
                .runs
                .get(id)
                .and_then(|run| run.acp.as_ref())
                .is_some_and(|acp| !acp.commands.is_closed())
        })?;
        if open {
            Ok(())
        } else {
            Err(OpError::Invalid(NO_AGENT.into()))
        }
    }

    pub(in crate::thread) async fn cancel(
        handle: &WorkspaceHandle,
        id: &ThreadId,
    ) -> Result<OpResult> {
        if handle.link(id)? != Link::Acp {
            return Err(OpError::Invalid(
                "this is a terminal thread; stop it instead".into(),
            ));
        }
        if !handle.read_thread(id, |thread| thread.turn.open())? {
            return Err(OpError::Invalid("the agent is not answering".into()));
        }
        send(handle, id, AcpCommand::Cancel)?;
        withdraw_questions(handle, id).await?;
        Ok(OpResult::Done)
    }

    pub(super) async fn withdraw_questions(handle: &WorkspaceHandle, id: &ThreadId) -> Result<()> {
        let raised = handle.update(|workspace, _| {
            let open: std::collections::BTreeSet<_> = workspace.pending.keys().cloned().collect();
            workspace
                .runs
                .get_mut(id)
                .and_then(|run| run.acp.as_mut())
                .map_or_default(|acp| std::mem::take(&mut acp.raised))
                .into_iter()
                .filter(|raised| open.contains(&raised.id))
                .collect::<Vec<_>>()
        })?;
        for raised in raised {
            handle.withdraw(raised).await?;
        }
        Ok(())
    }
}

mod event {
    use std::time::Duration;

    use kg_domain::{EventKind, ThreadOption, TurnOutcome};
    use kg_terminal::Exit;

    use super::link::FileSupport;
    use super::map;
    use super::proto::RpcError;

    #[derive(Debug, thiserror::Error)]
    pub(super) enum AcpError {
        #[error("could not start {program} in {cwd}: {source}")]
        Spawn {
            program: String,
            cwd: String,
            source: std::io::Error,
        },
        #[error("the agent gave no pipes")]
        NoPipes,
        #[error("could not set up the agent's pipes: {0}")]
        Pipes(#[source] std::io::Error),
        #[error("{0}")]
        Handshake(Timeout),
        #[error(transparent)]
        Protocol(#[from] RpcError),
        #[error("the agent could not fork the conversation: {0}")]
        Fork(#[source] RpcError),
        #[error("the thread ended")]
        Ended,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(super) enum Timeout {
        Idle(Duration),
        Max(Duration),
    }

    impl std::fmt::Display for Timeout {
        fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Idle(duration) => write!(
                    formatter,
                    "the agent stopped responding during startup ({} s without progress)",
                    duration.as_secs()
                ),
                Self::Max(duration) => write!(
                    formatter,
                    "the agent did not finish starting in {} s",
                    duration.as_secs()
                ),
            }
        }
    }

    #[derive(Debug)]
    pub(super) enum AcpEvent {
        Session {
            id: String,
            restored: Restored,
            options: Vec<ThreadOption>,
            support: SessionSupport,
            replay: Replay,
            pinned: Vec<String>,
        },
        Log(EventKind),
        Chunk {
            thought: bool,
            text: String,
            message_id: Option<String>,
        },
        Permission {
            tool: kg_domain::ToolCall,
            options: Vec<kg_domain::InteractionOption>,
            answer: async_channel::Sender<crate::workspace::Reply>,
        },
        PermissionsCleared,
        TurnDone {
            outcome: TurnOutcome,
            error: Option<String>,
        },
        Cursor(map::Cursor),
        Ended {
            exit: Option<Exit>,
            error: Option<String>,
        },
    }

    #[derive(Clone, Copy, Debug)]
    pub(super) struct SessionSupport {
        pub(super) files: FileSupport,
        pub(super) note: bool,
        pub(super) forks: bool,
    }

    #[derive(Debug)]
    pub(super) enum Restored {
        Loaded,
        New,
        Refused(String),
        Forked,
    }

    #[derive(Debug, Default)]
    pub(super) struct Replay {
        pub(super) messages: Vec<(Option<String>, String)>,
        pub(super) cursors: Vec<map::Cursor>,
    }
}

#[cfg(any(test, feature = "test"))]
pub(crate) mod fake {
    use crate::runtime::Runtime;

    use super::Acp;
    use super::link::AcpCommand;

    pub(crate) fn connect(runtime: &Runtime) -> Acp {
        let (commands, prompts) = async_channel::unbounded::<AcpCommand>();
        let (stop, _) = async_channel::bounded(1);
        let connection = runtime.spawn(async move { while prompts.recv().await.is_ok() {} });
        Acp {
            commands,
            raised: Vec::new(),
            files: Some(super::link::FileSupport {
                images: true,
                embedded: true,
            }),
            note: false,
            edit: None,
            placed: std::collections::HashMap::new(),
            prompted: None,
            _stop: stop,
            _connection: connection,
        }
    }
}

mod seen {
    use std::collections::{HashMap, HashSet};

    use kg_domain::{ToolCall, ToolStatus};

    #[derive(Default)]
    pub(super) struct Unread(HashSet<String>);

    impl Unread {
        pub(super) fn once(&mut self, key: &str, line: impl FnOnce() -> String) {
            if self.0.insert(key.to_owned()) {
                crate::log::error(format_args!("{}", line()));
            }
        }
    }

    #[derive(Default)]
    pub(super) struct Repeats(HashMap<String, (u64, usize)>);

    fn fingerprint(output: &str) -> (u64, usize) {
        use std::hash::{Hash as _, Hasher as _};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        output.hash(&mut hasher);
        (hasher.finish(), output.len())
    }

    impl Repeats {
        #[cfg(test)]
        pub(super) fn is_empty(&self) -> bool {
            self.0.is_empty()
        }

        pub(super) fn clear(&mut self) {
            self.0.clear();
        }

        pub(super) fn repeats(&mut self, tool: &ToolCall) -> bool {
            let last = self.0.remove(&tool.id);
            let Some(output) = &tool.output else {
                return false;
            };
            if matches!(
                tool.status,
                Some(ToolStatus::Completed | ToolStatus::Failed)
            ) {
                return false;
            }
            let only_output = tool.name.is_none()
                && tool.kind.is_none()
                && tool.title.is_none()
                && tool.status.is_none()
                && tool.input.is_none()
                && tool.diff.is_empty()
                && tool.locations.is_empty();
            let current = fingerprint(output);
            self.0.insert(tool.id.clone(), current);
            only_output && last.is_some_and(|last| last == current)
        }
    }
}

mod guard {
    use std::path::Path;

    use serde_json::json;

    use super::wire::{ContentBlock, Meta, SystemPrompt, TextContent};
    use crate::thread::AcpForwardedOptions;

    pub(super) fn prompt(note: Option<&str>, advertised: bool) -> Option<SystemPrompt> {
        let note = note.filter(|_| advertised)?;
        Some(SystemPrompt::new(vec![ContentBlock::Text(
            TextContent::new(note),
        )]))
    }

    const CLAUDE_ISOLATION_KEY: &str = concat!("sand", "box");
    const CLAUDE_AUTO_ALLOW_KEY: &str = concat!("autoAllowBashIfSand", "boxed");

    pub(super) fn meta(
        include_guard: bool,
        plugin: Option<&Path>,
        allow_native_subagents: bool,
        forwarded: &AcpForwardedOptions,
    ) -> Option<Meta> {
        if !include_guard && forwarded.is_empty() {
            return None;
        }
        let mut options = serde_json::Map::new();
        if include_guard {
            options.insert("allowedTools".into(), json!(["mcp__kagan__*"]));
            if !allow_native_subagents {
                options.insert("disallowedTools".into(), json!(["Task", "Agent"]));
            }
            if let Some(plugin) = plugin {
                options.insert(
                    "plugins".into(),
                    json!([{ "type": "local", "path": plugin.to_string_lossy() }]),
                );
            }
        }
        if let Some(mode) = &forwarded.permission_mode {
            options.insert("permissionMode".into(), json!(mode));
        }
        if let Some(isolation) = &forwarded.isolation {
            let mut isolation_opts = serde_json::Map::new();
            isolation_opts.insert("enabled".into(), json!(true));
            if isolation == "workspace-write" {
                isolation_opts.insert(CLAUDE_AUTO_ALLOW_KEY.into(), json!(true));
            }
            options.insert(
                CLAUDE_ISOLATION_KEY.into(),
                serde_json::Value::Object(isolation_opts),
            );
        }
        if !forwarded.add_dirs.is_empty() {
            options.insert("additionalDirectories".into(), json!(forwarded.add_dirs));
        }
        Some(Meta::from_iter([(
            "claudeCode".to_owned(),
            json!({ "options": serde_json::Value::Object(options) }),
        )]))
    }

    #[cfg(test)]
    mod tests {
        use super::meta;
        use crate::thread::AcpForwardedOptions;

        #[test]
        fn meta_preallows_kagan_mcp_and_respects_native_subagents_flag() {
            let forwarded = AcpForwardedOptions {
                permission_mode: Some("acceptEdits".into()),
                isolation: Some("workspace-write".into()),
                add_dirs: vec!["/tmp/extra".into()],
            };
            let blocked = meta(true, None, false, &forwarded).unwrap();
            let blocked_json = serde_json::to_value(&blocked).unwrap();
            let opts = &blocked_json["claudeCode"]["options"];
            assert_eq!(opts["allowedTools"], serde_json::json!(["mcp__kagan__*"]));
            assert_eq!(
                opts["disallowedTools"],
                serde_json::json!(["Task", "Agent"])
            );
            assert_eq!(opts["permissionMode"], serde_json::json!("acceptEdits"));
            assert_eq!(
                opts[super::CLAUDE_ISOLATION_KEY]["enabled"],
                serde_json::json!(true)
            );
            assert_eq!(
                opts[super::CLAUDE_ISOLATION_KEY][super::CLAUDE_AUTO_ALLOW_KEY],
                serde_json::json!(true)
            );
            assert_eq!(
                opts["additionalDirectories"],
                serde_json::json!(["/tmp/extra"])
            );

            let read_only = AcpForwardedOptions {
                permission_mode: None,
                isolation: Some("read-only".into()),
                add_dirs: Vec::new(),
            };
            let ro_meta = meta(false, None, false, &read_only).unwrap();
            let ro_json = serde_json::to_value(&ro_meta).unwrap();
            let ro_isolation = &ro_json["claudeCode"]["options"][super::CLAUDE_ISOLATION_KEY];
            assert_eq!(ro_isolation["enabled"], serde_json::json!(true));
            assert!(ro_isolation.get(super::CLAUDE_AUTO_ALLOW_KEY).is_none());

            let allowed = meta(true, None, true, &AcpForwardedOptions::default()).unwrap();
            let allowed_json = serde_json::to_value(&allowed).unwrap();
            assert!(
                allowed_json["claudeCode"]["options"]
                    .get("disallowedTools")
                    .is_none()
            );
            assert_eq!(
                allowed_json["claudeCode"]["options"]["allowedTools"],
                serde_json::json!(["mcp__kagan__*"])
            );
        }
    }
}

mod startup {
    use std::future::Future;
    use std::time::Duration;

    use futures::future::{Either, select};
    use kg_domain::{EventKind, NoticeSeverity};

    use crate::runtime::Runtime;

    use super::event::AcpEvent;
    use super::event::Timeout;
    use super::transport::{self, Progress};

    pub(super) const SLOW_START: Duration = Duration::from_secs(10);
    pub(super) const IDLE_BUDGET: Duration = Duration::from_secs(45);
    pub(super) const MAX_STARTUP: Duration = Duration::from_secs(120);
    const MIN_MAX_STARTUP_SECS: u64 = 10;
    const MAX_MAX_STARTUP_SECS: u64 = 600;
    const TIMEOUT_ENV: &str = "KG_AGENT_STARTUP_TIMEOUT_SECS";
    const SLOW_NOTICE: &str = "Agent is still starting…";

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(super) struct Timing {
        pub(super) slow_start: Duration,
        pub(super) idle_budget: Duration,
        pub(super) max_startup: Duration,
    }

    impl Timing {
        pub(super) fn from_env() -> Self {
            Self {
                slow_start: SLOW_START,
                idle_budget: IDLE_BUDGET,
                max_startup: Duration::from_secs(max_startup_secs(
                    std::env::var(TIMEOUT_ENV).ok().as_deref(),
                )),
            }
        }
    }

    fn max_startup_secs(value: Option<&str>) -> u64 {
        value
            .and_then(|text| text.trim().parse::<u64>().ok())
            .map_or(MAX_STARTUP.as_secs(), |seconds| {
                seconds.clamp(MIN_MAX_STARTUP_SECS, MAX_MAX_STARTUP_SECS)
            })
    }

    pub(super) enum Stop<E> {
        Failed(E),
        Timeout(Timeout),
    }

    fn poll_interval(timing: &Timing) -> Duration {
        let shortest = timing
            .slow_start
            .min(timing.idle_budget)
            .min(timing.max_startup);
        (shortest / 4)
            .max(Duration::from_millis(1))
            .min(Duration::from_millis(250))
    }

    fn remaining(deadline: Duration, elapsed: Duration) -> Duration {
        deadline
            .saturating_sub(elapsed)
            .max(Duration::from_millis(1))
    }

    pub(super) async fn watch<T, E>(
        work: impl Future<Output = Result<T, E>>,
        progress: Progress,
        events: &async_channel::Sender<AcpEvent>,
        runtime: &Runtime,
        timing: Timing,
    ) -> Result<T, Stop<E>> {
        let mut work = Box::pin(work);
        let started = runtime.now();
        let mut seen = progress.generation();
        let mut last_progress = started;
        let mut noticed = false;
        let tick = poll_interval(&timing);
        loop {
            let now = runtime.now();
            let generation = progress.generation();
            if generation != seen {
                seen = generation;
                last_progress = now;
            }
            let elapsed = now.saturating_duration_since(started);
            if elapsed >= timing.max_startup {
                return Err(Stop::Timeout(Timeout::Max(timing.max_startup)));
            }
            let idle = now.saturating_duration_since(last_progress);
            if idle >= timing.idle_budget {
                return Err(Stop::Timeout(Timeout::Idle(timing.idle_budget)));
            }
            if !noticed && elapsed >= timing.slow_start {
                noticed = true;
                transport::send(
                    events,
                    AcpEvent::Log(EventKind::Notice {
                        severity: NoticeSeverity::Info,
                        text: SLOW_NOTICE.into(),
                    }),
                )
                .await;
            }
            let mut wait = tick;
            if !noticed {
                wait = wait.min(remaining(timing.slow_start, elapsed));
            }
            wait = wait
                .min(remaining(timing.max_startup, elapsed))
                .min(remaining(timing.idle_budget, idle));
            match select(work.as_mut(), runtime.timer(wait)).await {
                Either::Left((result, _)) => return result.map_err(Stop::Failed),
                Either::Right(_) => {}
            }
        }
    }

    #[cfg(test)]
    #[path = "startup_test.rs"]
    mod tests;
}

pub(super) mod command {
    use std::ffi::OsString;
    use std::path::Path;

    use crate::host::database::{Database, Result};
    use crate::thread::program::{
        AcpForwardedOptions, ResolveError, ResolvedProgram, resolve_program,
    };

    const ISOLATION_FLAG: &str = concat!("--sand", "box");
    const CODEX_ISOLATION_KEY: &str = concat!("sand", "box_mode");
    const CODEX_WRITABLE_ROOTS_KEY: &str = concat!("sand", "box_workspace_write.writable_roots");

    #[cfg(test)]
    pub(crate) fn resolve_acp(
        line: &str,
        direct_acp: bool,
        environment: Option<&crate::host::program::ProgramEnvironment>,
        home: Option<&Path>,
    ) -> std::result::Result<ResolvedProgram, ResolveError> {
        resolve_acp_in(line, direct_acp, environment, home)
    }

    pub(crate) async fn saved_as_acp(database: &Database, line: &str) -> Result<bool> {
        let line = line.trim().to_owned();
        database
            .call(move |store| {
                Ok(store
                    .saved_programs()?
                    .into_iter()
                    .any(|saved| saved.acp && saved.line.trim() == line))
            })
            .await
    }

    pub(crate) fn resolve_acp_in(
        line: &str,
        direct_acp: bool,
        environment: Option<&crate::host::program::ProgramEnvironment>,
        home: Option<&Path>,
    ) -> std::result::Result<ResolvedProgram, ResolveError> {
        let (name, person_args) = kg_domain::split_program(line)?;
        if let Some(command) = kg_domain::chat_command(line) {
            let own = Path::new(&name).file_stem() == Path::new(command.program).file_stem();
            if own {
                let found = resolve_program(line, environment, home)?;
                let mut args: Vec<OsString> = command.args.iter().map(OsString::from).collect();
                args.extend(found.args);
                return Ok(ResolvedProgram {
                    path: found.path,
                    args,
                    forwarded: AcpForwardedOptions::default(),
                    unmapped: Vec::new(),
                });
            }
            if !direct_acp {
                let stem = Path::new(&name)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or_default();
                let found = resolve_program(command.program, environment, home)?;
                let mut args: Vec<OsString> = command.args.iter().map(OsString::from).collect();
                let (forwarded, unmapped) = extract_acp_options(stem, &person_args, &mut args);
                return Ok(ResolvedProgram {
                    path: found.path,
                    args,
                    forwarded,
                    unmapped,
                });
            }
        }
        if direct_acp {
            return resolve_program(line, environment, home);
        }
        Err(ResolveError::NoCommand(name))
    }

    fn extract_acp_options(
        stem: &str,
        person_args: &[String],
        adapter_args: &mut Vec<OsString>,
    ) -> (AcpForwardedOptions, Vec<String>) {
        let mut forwarded = AcpForwardedOptions::default();
        let mut unmapped = Vec::new();
        let mut i = 0;
        while i < person_args.len() {
            let arg = &person_args[i];
            if let Some((flag, val)) = split_flag_value(person_args, &mut i, "--permission-mode") {
                if stem == "claude" && !kg_domain::ModeRisk::of(&val, &val) {
                    forwarded.permission_mode = Some(val);
                } else {
                    unmapped.push(format!("{flag} {val}"));
                }
            } else if let Some((flag, val)) = split_flag_value(person_args, &mut i, ISOLATION_FLAG)
                .or_else(|| split_flag_value(person_args, &mut i, "-s"))
            {
                if matches!(stem, "claude" | "codex") && is_safe_isolation(&val) {
                    forwarded.isolation = Some(val);
                } else {
                    unmapped.push(format!("{flag} {val}"));
                }
            } else if let Some((flag, val)) = split_flag_value(person_args, &mut i, "--add-dir") {
                if matches!(stem, "claude" | "codex") {
                    forwarded.add_dirs.push(val);
                } else {
                    unmapped.push(format!("{flag} {val}"));
                }
            } else {
                unmapped.push(arg.clone());
            }
            i += 1;
        }
        if stem == "codex" {
            if let Some(mode) = &forwarded.isolation {
                adapter_args.push(OsString::from("-c"));
                adapter_args.push(OsString::from(format!("{CODEX_ISOLATION_KEY}=\"{mode}\"")));
            }
            if !forwarded.add_dirs.is_empty()
                && let Ok(roots) = serde_json::to_string(&forwarded.add_dirs)
            {
                adapter_args.push(OsString::from("-c"));
                adapter_args.push(OsString::from(format!(
                    "{CODEX_WRITABLE_ROOTS_KEY}={roots}"
                )));
            }
        }
        (forwarded, unmapped)
    }

    fn split_flag_value(
        args: &[String],
        index: &mut usize,
        name: &str,
    ) -> Option<(String, String)> {
        let arg = args.get(*index)?;
        if arg == name {
            let val = args.get(*index + 1)?.clone();
            *index += 1;
            Some((arg.clone(), val))
        } else {
            arg.strip_prefix(&format!("{name}="))
                .map(|val| (name.to_owned(), val.to_owned()))
        }
    }

    fn is_safe_isolation(val: &str) -> bool {
        matches!(val, "workspace-write" | "read-only")
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn extracts_safe_acp_options_and_reports_unmapped_flags() {
            let mut adapter = Vec::new();
            let (forwarded, unmapped) = super::extract_acp_options(
                "claude",
                &[
                    "--permission-mode".into(),
                    "acceptEdits".into(),
                    super::ISOLATION_FLAG.into(),
                    "workspace-write".into(),
                    "--add-dir".into(),
                    "/tmp/extra".into(),
                    "--verbose".into(),
                    "--permission-mode".into(),
                    "bypassPermissions".into(),
                ],
                &mut adapter,
            );
            assert_eq!(forwarded.permission_mode.as_deref(), Some("acceptEdits"));
            assert_eq!(forwarded.isolation.as_deref(), Some("workspace-write"));
            assert_eq!(forwarded.add_dirs, vec!["/tmp/extra"]);
            assert_eq!(
                unmapped,
                vec!["--verbose", "--permission-mode bypassPermissions"]
            );

            let mut codex_adapter = Vec::new();
            let (codex_fwd, codex_unmapped) = super::extract_acp_options(
                "codex",
                &[
                    super::ISOLATION_FLAG.into(),
                    "workspace-write".into(),
                    "--add-dir".into(),
                    "/tmp/extra".into(),
                    "--unknown".into(),
                ],
                &mut codex_adapter,
            );
            assert_eq!(codex_fwd.isolation.as_deref(), Some("workspace-write"));
            assert_eq!(
                codex_adapter,
                vec![
                    std::ffi::OsString::from("-c"),
                    std::ffi::OsString::from(format!(
                        "{}=\"workspace-write\"",
                        super::CODEX_ISOLATION_KEY
                    )),
                    std::ffi::OsString::from("-c"),
                    std::ffi::OsString::from(format!(
                        "{}=[\"/tmp/extra\"]",
                        super::CODEX_WRITABLE_ROOTS_KEY
                    )),
                ]
            );
            assert_eq!(codex_unmapped, vec!["--unknown"]);

            let mut other_adapter = Vec::new();
            let (other_fwd, other_unmapped) = super::extract_acp_options(
                "gemini",
                &[
                    super::ISOLATION_FLAG.into(),
                    "workspace-write".into(),
                    "-s".into(),
                    "read-only".into(),
                    "--add-dir".into(),
                    "/tmp/extra".into(),
                ],
                &mut other_adapter,
            );
            assert!(other_fwd.is_empty());
            assert!(other_adapter.is_empty());
            assert_eq!(
                other_unmapped,
                vec![
                    format!("{} workspace-write", super::ISOLATION_FLAG),
                    "-s read-only".to_owned(),
                    "--add-dir /tmp/extra".to_owned(),
                ]
            );
        }
    }
}

mod permission {
    use std::collections::{HashSet, VecDeque};
    use std::path::{Path, PathBuf};

    use kg_domain::{ToolCall, ToolKind, split_program};

    use super::event::AcpEvent;
    use super::map;
    use super::proto::Responder;
    use super::wire::{
        PermissionOption, PermissionOptionId, PermissionOptionKind, RequestPermissionOutcome,
        RequestPermissionRequest, RequestPermissionResponse, SelectedPermissionOutcome,
    };

    const KAGAN_MCP_PREFIX: &str = "mcp__kagan__";
    const KG_SHELL_SYNTAX: &[char] = &[';', '|', '&', '>', '<', '`', '(', '$', '\n', '\r'];
    const KG_ARG_EXPANSION: &[char] = &['\\', '{', '*', '?', '[', '^', '%'];
    const WINDOWS_QUOTES: &[char] = &[
        '\'', '\u{2018}', '\u{2019}', '\u{201a}', '\u{201b}', '\u{201c}', '\u{201d}', '\u{201e}',
    ];
    const SAFE_KG_CALLS: &[(&str, &[&str])] = &[
        (
            "thread",
            &[
                "get",
                "list",
                "events",
                "details",
                "links",
                "screen",
                "files",
                "interactions",
                "search",
                "queue",
                "parent",
                "archive",
                "unarchive",
                "rename",
                "mark-read",
                "metadata",
                "set-metadata",
                "stop",
                "cancel",
                "start-again",
                "option",
                "wait",
                "wait-event",
                "ask",
            ],
        ),
        ("environment", &["get"]),
        ("project", &["get", "list"]),
        ("preference", &["get"]),
        ("plugin", &["list"]),
    ];

    #[derive(Default)]
    pub(super) struct Asking {
        queue: VecDeque<Held>,
        grants: HashSet<(Option<ToolKind>, String)>,
        cli: Option<PathBuf>,
        approve_all: bool,
    }

    struct Held {
        answer: async_channel::Receiver<crate::workspace::Reply>,
        responder: Responder,
        grant_key: Option<(Option<ToolKind>, String)>,
        allow_always_ids: Vec<String>,
        auto_allow_id: Option<String>,
    }

    impl Asking {
        pub(super) fn with_cli(cli: PathBuf) -> Self {
            Self {
                cli: Some(cli),
                ..Self::default()
            }
        }

        pub(super) fn opening(
            &mut self,
        ) -> Option<&mut async_channel::Receiver<crate::workspace::Reply>> {
            self.queue.front_mut().map(|held| &mut held.answer)
        }

        pub(super) fn answered(
            &mut self,
            answer: Result<crate::workspace::Reply, async_channel::RecvError>,
        ) {
            let Some(asking) = self.queue.pop_front() else {
                return;
            };
            let response = match answer {
                Ok(reply) => {
                    if asking.allow_always_ids.contains(&reply.option)
                        && let Some(key) = asking.grant_key
                    {
                        self.grants.insert(key);
                    }
                    selected(reply.option)
                }
                Err(_) => cancelled(),
            };
            let _ = asking.responder.respond(response);
        }

        pub(super) fn cancel(&mut self) {
            for asking in self.queue.drain(..) {
                let _ = asking.responder.respond(cancelled());
            }
        }

        pub(super) fn set_approve_all(&mut self, enabled: bool) -> bool {
            self.approve_all = enabled;
            if !enabled {
                return false;
            }
            let drained: Vec<Held> = self.queue.drain(..).collect();
            let any = !drained.is_empty();
            for held in drained {
                let response = held.auto_allow_id.map_or_else(cancelled, selected);
                let _ = held.responder.respond(response);
            }
            any
        }

        pub(super) async fn ask(
            &mut self,
            request: RequestPermissionRequest,
            responder: Responder,
            events: &async_channel::Sender<AcpEvent>,
        ) {
            let options = map::options(&request.options);
            if options.is_empty() {
                let _ = responder.respond(cancelled());
                return;
            }
            let tool = map::tool_delta(request.tool_call);
            let grant_key = grant_key(&tool);
            if let Some(allow_id) =
                self.auto_allow_option(&tool, grant_key.as_ref(), &request.options)
            {
                let _ = responder.respond(selected(allow_id));
                return;
            }
            let allow_always_ids = request
                .options
                .iter()
                .filter(|option| option.kind == PermissionOptionKind::AllowAlways)
                .map(|option| option.option_id.to_string())
                .collect();
            let auto_allow_id = allow_always_or_once(&request.options);
            let (answer, answered) = async_channel::bounded(1);
            if events
                .send(AcpEvent::Permission {
                    tool,
                    options,
                    answer,
                })
                .await
                .is_err()
            {
                let _ = responder.respond(cancelled());
                return;
            }
            self.queue.push_back(Held {
                answer: answered,
                responder,
                grant_key,
                allow_always_ids,
                auto_allow_id,
            });
        }

        fn auto_allow_option(
            &self,
            tool: &ToolCall,
            grant_key: Option<&(Option<ToolKind>, String)>,
            options: &[PermissionOption],
        ) -> Option<String> {
            if self.approve_all {
                return allow_always_or_once(options);
            }
            let is_kagan_mcp = tool
                .name
                .as_deref()
                .is_some_and(|name| name.starts_with(KAGAN_MCP_PREFIX));
            let is_safe_kg = is_safe_kg_call(tool, self.cli.as_deref());
            let granted = grant_key.is_some_and(|key| self.grants.contains(key));
            if is_kagan_mcp || is_safe_kg || granted {
                allow_option(options)
            } else {
                None
            }
        }
    }

    fn is_safe_kg_call(tool: &ToolCall, cli: Option<&Path>) -> bool {
        matches!(tool.kind, None | Some(ToolKind::Execute))
            && command_text(tool.input.as_ref())
                .is_some_and(|command| is_safe_kg_command(command, cli))
    }

    fn command_text(input: Option<&serde_json::Value>) -> Option<&str> {
        let input = input?;
        let mut values = ["CommandLine", "command", "cmd"]
            .into_iter()
            .filter_map(|key| input.get(key));
        let value = values.next()?;
        if values.next().is_some() {
            return None;
        }
        value.as_str()
    }

    fn refuses_windows_quotes(command: &str) -> bool {
        command.contains(WINDOWS_QUOTES)
    }

    fn is_safe_kg_command(command: &str, cli: Option<&Path>) -> bool {
        if command.contains(KG_SHELL_SYNTAX) || (cfg!(windows) && refuses_windows_quotes(command)) {
            return false;
        }
        let Ok((program, args)) = split_program(command) else {
            return false;
        };
        let configured = cli.is_some_and(|cli| Path::new(&program) == cli);
        let bare = program == "kg" || (cfg!(windows) && program.eq_ignore_ascii_case("kg.exe"));
        if !(bare || configured) {
            return false;
        }
        if args
            .iter()
            .any(|arg| KG_ARG_EXPANSION.iter().any(|c| arg.contains(*c)))
        {
            return false;
        }
        if args.iter().any(|arg| arg.contains("--connect")) {
            return false;
        }
        let mut top = None;
        let mut sub = None;
        for word in args.iter().map(String::as_str) {
            if top.is_none() || sub.is_none() {
                if word == "--json" {
                    continue;
                }
                if word.starts_with('-') {
                    return false;
                }
            }
            if top.is_none() {
                top = Some(word);
            } else if sub.is_none() {
                sub = Some(word);
            } else {
                break;
            }
        }
        let (Some(top), Some(sub)) = (top, sub) else {
            return false;
        };
        SAFE_KG_CALLS
            .iter()
            .any(|(known, subs)| *known == top && subs.contains(&sub))
    }

    fn allow_option(options: &[PermissionOption]) -> Option<String> {
        options
            .iter()
            .find(|option| option.kind == PermissionOptionKind::AllowOnce)
            .or_else(|| {
                options
                    .iter()
                    .find(|option| option.kind == PermissionOptionKind::AllowAlways)
            })
            .map(|option| option.option_id.to_string())
    }

    fn allow_always_or_once(options: &[PermissionOption]) -> Option<String> {
        options
            .iter()
            .find(|option| option.kind == PermissionOptionKind::AllowAlways)
            .or_else(|| {
                options
                    .iter()
                    .find(|option| option.kind == PermissionOptionKind::AllowOnce)
            })
            .map(|option| option.option_id.to_string())
    }

    fn grant_key(tool: &ToolCall) -> Option<(Option<ToolKind>, String)> {
        let scope = tool
            .name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())?;
        Some((tool.kind, scope.to_owned()))
    }

    fn selected(option: String) -> RequestPermissionResponse {
        RequestPermissionResponse::new(RequestPermissionOutcome::Selected(
            SelectedPermissionOutcome::new(PermissionOptionId::new(option)),
        ))
    }

    fn cancelled() -> RequestPermissionResponse {
        RequestPermissionResponse::new(RequestPermissionOutcome::Cancelled)
    }

    #[cfg(test)]
    #[path = "permission_test.rs"]
    mod tests;
}
