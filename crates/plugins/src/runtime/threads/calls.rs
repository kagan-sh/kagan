use crate::area::{argument, error, from_host, optional};
use crate::module::{HostArguments, HostError};
use crate::runtime::context::with_app;
use crate::runtime::error_kind::HostErrorKind;
use crate::runtime::host::PluginHostHandle;
use kg_domain::{
    AskField, DiffOp, DiffQuery, DiffScope, EnvironmentOp, EnvironmentSpec, InteractionOption,
    Link, Metadata, Op, OptionChoice, Order, PluginId, ProjectId, ProjectOp, Run, ThreadId,
    ThreadOp, Timestamp, Visibility,
};
use serde::Deserialize;
use serde_json::Value;

type Build = fn(&HostArguments, &PluginId) -> Result<Op, HostError>;

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct ListOptions {
    project_id: Option<ProjectId>,
    archived: Option<bool>,
    limit: Option<u32>,
    before: Option<Timestamp>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SendIfIdleOptions {
    #[serde(default)]
    queue_if_busy: bool,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct EventsOptions {
    pub(crate) after_seq: Option<u64>,
    pub(crate) limit: Option<u32>,
    pub(crate) order: Option<Order>,
}

fn thread(op: ThreadOp) -> Op {
    Op::Thread(op)
}

fn id(args: &HostArguments) -> Result<ThreadId, HostError> {
    Ok(ThreadId(args.string(0)?.to_owned()))
}

pub(super) const CALLS: [(&str, Build); 30] = [
    ("get", |a, _| Ok(thread(ThreadOp::Get { id: id(a)? }))),
    ("list", |a, _| {
        let ListOptions {
            project_id,
            archived,
            limit,
            before,
        } = optional(a, 0)?;
        Ok(thread(ThreadOp::List {
            project_id,
            archived,
            limit,
            before,
        }))
    }),
    ("stop", |a, _| Ok(thread(ThreadOp::Stop { id: id(a)? }))),
    ("startAgain", |a, _| {
        Ok(thread(ThreadOp::StartAgain { id: id(a)? }))
    }),
    ("send", |a, _| {
        Ok(thread(ThreadOp::Send {
            id: id(a)?,
            text: Some(a.string(1)?.to_owned()),
            file: None,
        }))
    }),
    ("sendIfIdle", |a, _| {
        let options = match a.get(2) {
            None => SendIfIdleOptions::default(),
            Some(value) if from_host(value) == Value::Null => SendIfIdleOptions::default(),
            Some(_) => argument(a, 2)?,
        };
        Ok(thread(ThreadOp::SendIfIdle {
            id: id(a)?,
            text: a.string(1)?.to_owned(),
            queue_if_busy: options.queue_if_busy,
        }))
    }),
    ("queue", |a, _| Ok(thread(ThreadOp::Queue { id: id(a)? }))),
    ("unqueue", |a, _| {
        let id = id(a)?;
        let message: u64 = a.string(1)?.parse().map_err(|_| error("bad messageId"))?;
        Ok(thread(ThreadOp::Unqueue { id, message }))
    }),
    ("archive", |a, _| {
        Ok(thread(ThreadOp::Archive { id: id(a)? }))
    }),
    ("unarchive", |a, _| {
        Ok(thread(ThreadOp::Unarchive { id: id(a)? }))
    }),
    ("remove", |a, _| {
        Ok(thread(ThreadOp::Delete {
            id: id(a)?,
            approval_thread_id: None,
        }))
    }),
    ("setPinned", |a, _| {
        Ok(thread(ThreadOp::SetPinned {
            id: id(a)?,
            pinned: argument(a, 1)?,
        }))
    }),
    ("setOption", set_option),
    ("rename", |a, _| {
        Ok(thread(ThreadOp::Rename {
            id: id(a)?,
            title: a.string(1)?.to_owned(),
        }))
    }),
    ("reparent", |a, _| {
        Ok(thread(ThreadOp::SetParent {
            id: id(a)?,
            parent_thread_id: optional::<Option<ThreadId>>(a, 1)?,
        }))
    }),
    ("markRead", |a, _| {
        Ok(thread(ThreadOp::MarkRead { id: id(a)? }))
    }),
    ("pendingInteractions", |a, _| {
        Ok(thread(ThreadOp::Interactions { id: id(a)? }))
    }),
    ("metadata", |a, plugin| {
        Ok(thread(ThreadOp::Metadata {
            id: id(a)?,
            plugin_id: plugin.clone(),
        }))
    }),
    ("setMetadata", |a, plugin| {
        Ok(thread(ThreadOp::SetMetadata {
            id: id(a)?,
            plugin_id: plugin.clone(),
            value: from_host(a.value(1)?),
        }))
    }),
    ("events", |a, _| {
        let EventsOptions {
            after_seq,
            limit,
            order,
        } = argument(a, 1)?;
        Ok(thread(ThreadOp::Events {
            id: id(a)?,
            after_seq,
            before_seq: None,
            limit,
            order,
            kind: None,
            all: false,
        }))
    }),
    ("waitEvent", |a, _| {
        let WaitEventOptions {
            kind,
            after_seq,
            timeout_ms,
        } = argument(a, 1)?;
        Ok(thread(ThreadOp::WaitEvent {
            id: id(a)?,
            kind,
            after_seq,
            timeout_ms,
        }))
    }),
    ("wait", |a, _| {
        let WaitOptions { timeout_ms } = argument(a, 1)?;
        Ok(thread(ThreadOp::Wait {
            id: id(a)?,
            timeout_ms,
        }))
    }),
    ("ask", |a, _| ask_person(a)),
    ("projects", |_, _| Ok(Op::Project(ProjectOp::List))),
    ("project", |a, _| {
        Ok(Op::Project(ProjectOp::Get {
            id: argument(a, 0)?,
        }))
    }),
    ("environment", |a, _| {
        Ok(Op::Environment(EnvironmentOp::Get {
            id: argument(a, 0)?,
        }))
    }),
    ("restoreEnvironment", |a, _| {
        Ok(Op::Environment(EnvironmentOp::Restore {
            thread_id: argument(a, 0)?,
        }))
    }),
    ("spawn", spawn_thread),
    ("changes", |a, _| shown_diff(a, None)),
    ("diff", |a, _| shown_diff(a, Some(a.string(2)?.to_owned()))),
];

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WaitEventOptions {
    #[serde(rename = "type")]
    kind: String,
    after_seq: Option<u64>,
    timeout_ms: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WaitOptions {
    timeout_ms: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PluginSpawn {
    project_id: ProjectId,
    program: String,
    link: Option<Link>,
    title: Option<String>,
    environment: EnvironmentSpec,
    visibility: Option<Visibility>,
    parent_thread_id: Option<ThreadId>,
    #[serde(default)]
    quiet: bool,
    lifecycle_owner_thread_id: Option<ThreadId>,
    options: Option<std::collections::BTreeMap<String, String>>,
    prompt: Option<String>,
    metadata: Option<Value>,
}

fn set_option(args: &HostArguments, _: &PluginId) -> Result<Op, HostError> {
    let id = id(args)?;
    let option = args.string(1)?;
    let value = args.string(2)?;
    if kg_domain::ModeRisk::of(value, value) {
        return Err(HostErrorKind::Invalid.error(format!(
            "plugins cannot set the dangerous mode {value} for {option}"
        )));
    }
    Ok(thread(ThreadOp::Option {
        id,
        option: option.to_owned(),
        value: value.to_owned(),
    }))
}

fn spawn_thread(args: &HostArguments, plugin: &PluginId) -> Result<Op, HostError> {
    let spawn: PluginSpawn = argument(args, 0)?;
    Ok(Op::Thread(ThreadOp::Run(Box::new(Run {
        link: spawn.link.unwrap_or_default(),
        project_id: spawn.project_id,
        program: spawn.program,
        title: spawn.title,
        environment: spawn.environment,
        visibility: spawn.visibility,
        parent_thread_id: spawn.parent_thread_id,
        quiet: spawn.quiet,
        lifecycle_owner_thread_id: spawn.lifecycle_owner_thread_id,
        options: spawn
            .options
            .unwrap_or_default()
            .into_iter()
            .map(|(id, value)| OptionChoice { id, value })
            .collect(),
        prompt: spawn.prompt,
        prompt_file: None,
        metadata: spawn.metadata.map(|value| Metadata {
            plugin_id: plugin.clone(),
            value,
        }),
    }))))
}

// A plugin reads the changes of a thread kagan lists, never of a hidden or archived one.
pub(crate) fn shown_thread(id: &ThreadId, cx: &PluginHostHandle) -> Result<(), HostError> {
    let workspace = cx.workspace();
    let listed = workspace
        .read(|workspace, _| {
            workspace.thread(id).is_some_and(|thread| {
                let record = thread.record();
                record.visibility == Visibility::Visible && record.archived_at.is_none()
            })
        })
        .map_err(error)?;
    if listed {
        Ok(())
    } else {
        Err(HostError::new(format!(
            "thread {id} is not in kagan's thread list"
        )))
    }
}

fn shown_diff(args: &HostArguments, path: Option<String>) -> Result<Op, HostError> {
    let thread_id = ThreadId(args.string(0)?.to_owned());
    let scope: DiffScope = argument(args, 1)?;
    with_app(|cx| shown_thread(&thread_id, cx))??;
    let query = DiffQuery::new(thread_id, scope);
    Ok(Op::Diff(match path {
        Some(path) => DiffOp::Show { query, path },
        None => DiffOp::List { query },
    }))
}

fn ask_person(args: &HostArguments) -> Result<Op, HostError> {
    let options = argument::<Vec<InteractionOption>>(args, 2)?;
    let fields = match args.get(3) {
        None => Vec::<AskField>::new(),
        Some(value) if from_host(value) == Value::Null => Vec::new(),
        Some(_) => argument::<Vec<AskField>>(args, 3)?,
    };
    let other = args
        .get(4)
        .is_some_and(|value| from_host(value) == Value::Bool(true));
    Ok(thread(ThreadOp::Ask {
        id: id(args)?,
        title: args.string(1)?.to_owned(),
        options,
        describe: Vec::new(),
        other,
        fields: Some(fields),
    }))
}
