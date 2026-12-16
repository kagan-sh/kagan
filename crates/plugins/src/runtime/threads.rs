use gpui_shell::{HostArguments, HostError, HostModule, HostValue};
use kg_core::Workspace;
use kg_domain::{
    AskField, DiffOp, DiffQuery, DiffScope, EnvironmentId, EnvironmentOp, EnvironmentSpec,
    InteractionOption, Link, Metadata, Op, OpResult, OptionChoice, Order, PluginId, Project,
    ProjectId, ProjectOp, Run, Section, SectionId, ThreadId, ThreadOp, ThreadStatus, Timestamp,
    Visibility, agent_mark,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::area::{argument, awaited, dispatch, error, from_host, to_host, with_app};

/// Must match the 256 KiB ceiling published for `threads.output`.
pub(crate) const OUTPUT_CAP: usize = 256 * 1024;

type Build = fn(&HostArguments, &PluginId) -> Result<Op, HostError>;

fn thread(op: ThreadOp) -> Op {
    Op::Thread(op)
}

fn id(args: &HostArguments) -> Result<ThreadId, HostError> {
    Ok(ThreadId(args.string(0)?.to_owned()))
}

const CALLS: [(&str, Build); 24] = [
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
    ("rename", |a, _| {
        Ok(thread(ThreadOp::Rename {
            id: id(a)?,
            title: a.string(1)?.to_owned(),
        }))
    }),
    ("markRead", |a, _| {
        Ok(thread(ThreadOp::MarkRead { id: id(a)? }))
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

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct ListOptions {
    project_id: Option<ProjectId>,
    archived: Option<bool>,
    limit: Option<u32>,
    before: Option<Timestamp>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub(super) struct EventsOptions {
    pub(super) after_seq: Option<u64>,
    pub(super) limit: Option<u32>,
    pub(super) order: Option<Order>,
}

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

pub(crate) fn module(plugin: &PluginId) -> HostModule {
    let mut module = HostModule::new("kagan/threads")
        .declarations(include_str!("threads.d.ts"))
        .function("sidebar", |_| {
            with_app(|cx| {
                serde_json::to_value(PluginSidebar::from(
                    &Workspace::global(cx).read(cx).sidebar(cx),
                ))
                .map(to_host)
                .map_err(error)
            })?
        })
        .async_function("output", read_output);
    for (name, build) in CALLS {
        let plugin = plugin.clone();
        module = module.async_function(name, move |args| dispatch(build(args, &plugin)?));
    }
    module
}

fn read_output(
    args: &HostArguments,
) -> Result<impl Future<Output = Result<HostValue, HostError>> + Send + use<>, HostError> {
    let id = ThreadId(args.string(0)?.to_owned());
    let output = with_app(|cx| awaited(Workspace::thread_output(&id, OUTPUT_CAP, cx), cx))?;
    Ok(async move {
        let text = output.await?.map_err(error)?;
        Ok(to_host(json!({ "output": text })))
    })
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
pub(crate) fn shown_thread(id: &ThreadId, cx: &gpui_kit::App) -> Result<(), HostError> {
    let listed = Workspace::global(cx)
        .read(cx)
        .thread(id)
        .is_some_and(|thread| {
            let record = thread.read(cx).record();
            record.visibility == Visibility::Visible && record.archived_at.is_none()
        });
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
    let query = DiffQuery {
        thread_id,
        scope,
        base: None,
        rev: (scope == DiffScope::Commit).then(|| "HEAD".to_owned()),
        worktrees: Vec::new(),
    };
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

pub(super) fn optional<T: serde::de::DeserializeOwned + Default>(
    args: &HostArguments,
    ix: usize,
) -> Result<T, HostError> {
    args.get(ix).map_or_else(
        || Ok(T::default()),
        |value| serde_json::from_value(from_host(value)).map_err(error),
    )
}

pub(crate) fn shown(result: OpResult) -> serde_json::Result<Value> {
    match &result {
        OpResult::Thread(thread) => serde_json::to_value(PluginThread::from(thread)),
        OpResult::Threads(threads) => {
            serde_json::to_value(threads.iter().map(PluginThread::from).collect::<Vec<_>>())
        }
        OpResult::Sidebar(sidebar) => serde_json::to_value(PluginSidebar::from(sidebar)),
        _ => Ok(match serde_json::to_value(result)? {
            Value::Object(fields) => fields.into_values().next().unwrap_or(Value::Null),
            _ => Value::Null,
        }),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PluginThread<'a> {
    id: &'a ThreadId,
    project_id: &'a ProjectId,
    environment_id: &'a Option<EnvironmentId>,
    title: &'a str,
    agent: Option<&'static str>,
    agent_mark: Option<&'static str>,
    status: ThreadStatus,
    visibility: Visibility,
    parent_thread_id: &'a Option<ThreadId>,
    lifecycle_owner_thread_id: &'a Option<ThreadId>,
    section_id: &'a Option<SectionId>,
    pinned: bool,
    last_read_at: Option<Timestamp>,
    latest_attention_at: Timestamp,
    archived_at: Option<Timestamp>,
    created_at: Timestamp,
    updated_at: Timestamp,
}

impl<'a> From<&'a kg_domain::Thread> for PluginThread<'a> {
    fn from(thread: &'a kg_domain::Thread) -> Self {
        // No `..`: a field added to the record must be shown or hidden here on purpose.
        let kg_domain::Thread {
            id,
            project_id,
            environment_id,
            title,
            title_locked: _,
            provider,
            link: _,
            status,
            visibility,
            parent_thread_id,
            quiet: _,
            notify: _,
            lifecycle_owner_thread_id,
            section_id,
            pinned,
            last_read_at,
            latest_attention_at,
            mark: _,
            archived_at,
            created_at,
            updated_at,
        } = thread;
        // Only an entry of kagan's own list, never the line: it can carry flags and keys.
        let mark = agent_mark(provider);
        Self {
            id,
            project_id,
            environment_id,
            title,
            agent: mark.map(|(name, _)| name),
            agent_mark: mark.map(|(_, path)| path),
            status: *status,
            visibility: *visibility,
            parent_thread_id,
            lifecycle_owner_thread_id,
            section_id,
            pinned: *pinned,
            last_read_at: *last_read_at,
            latest_attention_at: *latest_attention_at,
            archived_at: *archived_at,
            created_at: *created_at,
            updated_at: *updated_at,
        }
    }
}

#[derive(Serialize)]
struct PluginSidebar<'a> {
    projects: &'a [Project],
    sections: &'a [Section],
    threads: Vec<PluginThread<'a>>,
}

impl<'a> From<&'a kg_domain::Sidebar> for PluginSidebar<'a> {
    fn from(sidebar: &'a kg_domain::Sidebar) -> Self {
        let kg_domain::Sidebar {
            projects,
            sections,
            threads,
        } = sidebar;
        Self {
            projects,
            sections,
            threads: threads.iter().map(PluginThread::from).collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use gpui_shell::HostArguments;
    use kg_domain::{EnvironmentSpec, Link, OptionChoice, PluginId, ProjectId, Run, ThreadOp};
    use serde_json::json;

    use super::CALLS;

    fn build(name: &str, args: Vec<serde_json::Value>) -> kg_domain::Op {
        try_build(name, args).unwrap()
    }

    fn try_build(
        name: &str,
        args: Vec<serde_json::Value>,
    ) -> Result<kg_domain::Op, gpui_shell::HostError> {
        let (_, build) = CALLS.iter().find(|(call, _)| *call == name).unwrap();
        let args = HostArguments::new(args.into_iter().map(super::to_host));
        build(&args, &PluginId("dev.test".into()))
    }

    fn spawn(args: serde_json::Value) -> kg_domain::Op {
        build("spawn", vec![args])
    }

    fn try_spawn(args: serde_json::Value) -> Result<kg_domain::Op, gpui_shell::HostError> {
        try_build("spawn", vec![args])
    }

    fn minimal_spawn() -> serde_json::Value {
        json!({
            "projectId": "prj_1",
            "program": "sh",
            "environment": { "kind": "project-default" },
        })
    }

    fn cli_run(link: Link, options: &[(&str, &str)], prompt: Option<&str>) -> kg_domain::Op {
        kg_domain::Op::Thread(ThreadOp::Run(Box::new(Run {
            link,
            project_id: ProjectId("prj_1".into()),
            program: "sh".into(),
            title: None,
            environment: EnvironmentSpec::ProjectDefault,
            visibility: None,
            parent_thread_id: None,
            quiet: false,
            lifecycle_owner_thread_id: None,
            options: options
                .iter()
                .map(|(id, value)| OptionChoice {
                    id: (*id).into(),
                    value: (*value).into(),
                })
                .collect(),
            prompt: prompt.map(str::to_owned),
            prompt_file: None,
            metadata: None,
        })))
    }

    fn assert_same_refusal(args: serde_json::Value, link: Link, options: &[(&str, &str)]) {
        let prompt = args
            .get("prompt")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned);
        let refused = kg_domain::check(&spawn(args));
        assert!(refused.is_err());
        assert_eq!(
            refused,
            kg_domain::check(&cli_run(link, options, prompt.as_deref()))
        );
    }

    fn running(provider: &str) -> kg_domain::Thread {
        serde_json::from_value(json!({
            "id": "thr_1", "projectId": "prj_1", "environmentId": null, "title": "T",
            "titleLocked": false, "provider": provider, "link": "terminal", "status": "idle",
            "visibility": "visible", "parentThreadId": null, "lifecycleOwnerThreadId": null,
            "sectionId": null, "pinned": false, "lastReadAt": null, "latestAttentionAt": 0,
            "mark": "none", "archivedAt": null, "createdAt": 0, "updatedAt": 0
        }))
        .unwrap()
    }

    #[test]
    fn a_thread_shows_its_agent_and_mark_and_nothing_else_of_its_program_line() {
        let line = "/opt/bin/claude --model mx-secret-model --api-key sk-secret-123";
        let shown = super::shown(kg_domain::OpResult::Threads(vec![
            running(line),
            running("bash"),
            running("/opt/bin/my-tool --token sk-secret-456"),
        ]))
        .unwrap();
        assert_eq!(shown[0]["agent"], "claude");
        assert_eq!(shown[0]["agentMark"], "agents/claude.svg");
        assert_eq!(shown[1]["agent"], serde_json::Value::Null);
        assert_eq!(shown[1]["agentMark"], serde_json::Value::Null);
        assert_eq!(shown[2]["agent"], serde_json::Value::Null);
        assert!(shown[0].get("provider").is_none());
        let text = shown.to_string();
        for part in [
            "/opt/bin",
            "my-tool",
            "--model",
            "mx-secret",
            "--api-key",
            "--token",
            "sk-secret",
        ] {
            assert!(!text.contains(part), "{part} leaked: {text}");
        }
    }

    #[test]
    fn answer_and_output_are_not_calls() {
        assert!(
            CALLS
                .iter()
                .all(|(name, _)| !["answer", "output"].contains(name))
        );
    }

    #[test]
    fn an_ask_has_the_fields_it_is_given_and_none_for_null() {
        let options = json!([{ "id": "yes", "label": "Yes" }]);
        let field = json!([{ "type": "boolean", "id": "ok", "label": "OK" }]);
        let given = build(
            "ask",
            vec!["thr_1".into(), "Ship?".into(), options.clone(), field],
        );
        assert!(matches!(
            given,
            kg_domain::Op::Thread(kg_domain::ThreadOp::Ask { fields: Some(ref fields), .. }) if fields.len() == 1
        ));
        let none = build(
            "ask",
            vec!["thr_1".into(), "Ship?".into(), options, json!(null)],
        );
        assert!(matches!(
            none,
            kg_domain::Op::Thread(kg_domain::ThreadOp::Ask { fields: Some(ref fields), .. }) if fields.is_empty()
        ));
    }

    #[test]
    fn a_list_takes_the_options_it_is_given_and_its_defaults_otherwise() {
        let given = build("list", vec![json!({ "archived": true, "limit": 5 })]);
        assert!(matches!(
            given,
            kg_domain::Op::Thread(kg_domain::ThreadOp::List {
                archived: Some(true),
                limit: Some(5),
                ..
            })
        ));
        let bare = build("list", vec![]);
        assert!(matches!(
            bare,
            kg_domain::Op::Thread(kg_domain::ThreadOp::List {
                archived: None,
                limit: None,
                ..
            })
        ));
    }

    #[test]
    fn rename_is_the_thread_title() {
        let op = build("rename", vec!["thr_1".into(), "Notes".into()]);
        assert!(
            matches!(op, kg_domain::Op::Thread(kg_domain::ThreadOp::Rename { id, title }) if id.0 == "thr_1" && title == "Notes")
        );
    }

    #[test]
    fn a_spawn_without_a_link_stays_a_terminal_thread() {
        let kg_domain::Op::Thread(ThreadOp::Run(run)) = spawn(minimal_spawn()) else {
            panic!("spawn")
        };
        assert_eq!(run.link, Link::Terminal);
        assert!(run.options.is_empty());
        assert_eq!(run.prompt, None);
    }

    #[test]
    fn a_spawn_names_its_link_options_and_first_prompt() {
        let mut args = minimal_spawn();
        args["link"] = json!("acp");
        args["options"] = json!({ "model": "opus" });
        args["prompt"] = json!("hello");
        let kg_domain::Op::Thread(ThreadOp::Run(run)) = spawn(args) else {
            panic!("spawn")
        };
        assert_eq!(run.link, Link::Acp);
        assert_eq!(
            run.options,
            vec![OptionChoice {
                id: "model".into(),
                value: "opus".into(),
            }]
        );
        assert_eq!(run.prompt.as_deref(), Some("hello"));
    }

    #[test]
    fn a_spawn_refuses_what_the_command_line_refuses() {
        let mut terminal_prompt = minimal_spawn();
        terminal_prompt["prompt"] = json!("hi");
        assert_same_refusal(terminal_prompt, Link::Terminal, &[]);
        let mut over_cap = minimal_spawn();
        over_cap["link"] = json!("acp");
        over_cap["prompt"] = json!("x".repeat(1024 * 1024 + 1));
        assert_same_refusal(over_cap, Link::Acp, &[]);
        let mut terminal_options = minimal_spawn();
        terminal_options["options"] = json!({ "model": "opus" });
        assert_same_refusal(terminal_options, Link::Terminal, &[("model", "opus")]);
        let mut empty_option = minimal_spawn();
        empty_option["link"] = json!("acp");
        empty_option["options"] = json!({ "model": "" });
        assert_same_refusal(empty_option, Link::Acp, &[("model", "")]);
        let mut empty_key = minimal_spawn();
        empty_key["link"] = json!("acp");
        empty_key["options"] = json!({ "": "opus" });
        assert_same_refusal(empty_key, Link::Acp, &[("", "opus")]);
    }

    #[test]
    fn a_wide_prompt_is_capped_in_bytes_not_characters() {
        let wide = "é".repeat(600_000);
        assert!(wide.len() > 1024 * 1024);
        let cli = cli_run(Link::Acp, &[], Some(&wide));
        let mut args = minimal_spawn();
        args["link"] = json!("acp");
        args["prompt"] = json!(wide);
        let refused = kg_domain::check(&spawn(args));
        assert!(refused.is_err());
        assert_eq!(refused, kg_domain::check(&cli));
    }

    #[test]
    fn a_spawn_rejects_values_and_links_it_cannot_read() {
        let mut number = minimal_spawn();
        number["options"] = json!({ "model": 1 });
        assert!(try_spawn(number).is_err());
        let mut unknown_link = minimal_spawn();
        unknown_link["link"] = json!("tty");
        assert!(try_spawn(unknown_link).is_err());
        let mut unknown_field = minimal_spawn();
        unknown_field["agent"] = json!("worker");
        assert!(try_spawn(unknown_field).is_err());
    }

    #[test]
    fn null_options_spawn_like_no_options() {
        let mut args = minimal_spawn();
        args["options"] = serde_json::Value::Null;
        let kg_domain::Op::Thread(ThreadOp::Run(run)) = try_spawn(args).unwrap() else {
            panic!("spawn")
        };
        assert!(run.options.is_empty());
    }

    #[test]
    fn start_again_names_the_thread() {
        let op = build("startAgain", vec!["thr_1".into()]);
        assert!(
            matches!(op, kg_domain::Op::Thread(kg_domain::ThreadOp::StartAgain { id }) if id.0 == "thr_1")
        );
    }
}
