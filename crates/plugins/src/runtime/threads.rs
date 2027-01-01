use std::future::Future;

use crate::module::{HostArguments, HostError, HostModule, HostValue};
use kg_domain::{PluginId, ThreadId};
use serde_json::json;

use crate::area::{error, to_host};
use crate::runtime::context::with_app;
use crate::runtime::dispatch::dispatch_plugin;
use crate::runtime::tasks::awaited;

mod calls;
#[cfg(test)]
mod calls_test;
mod view;

use calls::CALLS;
pub(crate) use calls::shown_thread;
use view::PluginSidebar;
pub(crate) use view::shown;

/// Must match the 256 KiB ceiling published for `threads.output`.
pub(crate) const OUTPUT_CAP: usize = 256 * 1024;

pub(crate) fn module(plugin: &PluginId) -> HostModule {
    let mut module = HostModule::new("kagan/threads")
        .declarations(include_str!("threads.d.ts"))
        .function("sidebar", |_| {
            with_app(|cx| -> Result<HostValue, HostError> {
                let workspace = cx.workspace();
                workspace
                    .read(|workspace, _| {
                        let sidebar = workspace.sidebar();
                        let view = PluginSidebar::new(&sidebar, |thread| {
                            workspace.thread_indicator(thread)
                        });
                        serde_json::to_value(view).map(to_host).map_err(error)
                    })
                    .map_err(error)?
            })?
        })
        .async_function("output", read_output);
    for (name, build) in CALLS {
        let plugin = plugin.clone();
        module = module.async_function(name, move |args| {
            let op = build(args, &plugin)?;
            dispatch_plugin(op, &plugin)
        });
    }
    module
}

fn read_output(
    args: &HostArguments,
) -> Result<impl Future<Output = Result<HostValue, HostError>> + Send + use<>, HostError> {
    let id = ThreadId(args.string(0)?.to_owned());
    let output = with_app(|cx| {
        let workspace = cx.workspace();
        Ok::<_, HostError>(awaited(workspace.thread_output(&id, OUTPUT_CAP), cx))
    })??;
    Ok(async move {
        let text = output.await?.map_err(error)?;
        Ok(to_host(json!({ "output": text })))
    })
}

#[cfg(test)]
mod tests {
    use crate::module::HostArguments;
    use kg_domain::{EnvironmentSpec, Link, OptionChoice, PluginId, ProjectId, Run, ThreadOp};
    use serde_json::json;

    use super::calls::CALLS;

    fn build(name: &str, args: Vec<serde_json::Value>) -> kg_domain::Op {
        try_build(name, args).unwrap()
    }

    fn try_build(
        name: &str,
        args: Vec<serde_json::Value>,
    ) -> Result<kg_domain::Op, crate::module::HostError> {
        let (_, build) = CALLS.iter().find(|(call, _)| *call == name).unwrap();
        let args = HostArguments::new(args.into_iter().map(super::to_host));
        build(&args, &PluginId("dev.test".into()))
    }

    fn spawn(args: serde_json::Value) -> kg_domain::Op {
        build("spawn", vec![args])
    }

    fn try_spawn(args: serde_json::Value) -> Result<kg_domain::Op, crate::module::HostError> {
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
        let refused = kg_core::check(&spawn(args));
        assert!(refused.is_err());
        assert_eq!(
            refused,
            kg_core::check(&cli_run(link, options, prompt.as_deref()))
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
        let refused = kg_core::check(&spawn(args));
        assert!(refused.is_err());
        assert_eq!(refused, kg_core::check(&cli));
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
    fn set_option_allows_safe_modes_and_refuses_dangerous_ones() {
        let safe = build(
            "setOption",
            vec!["thr_1".into(), "mode".into(), "auto".into()],
        );
        assert!(
            matches!(
                &safe,
                kg_domain::Op::Thread(ThreadOp::Option { id, option, value })
                    if id.0 == "thr_1" && option == "mode" && value == "auto"
            ),
            "{safe:?}"
        );
        for (option, value) in [("model", "opus"), ("thought_level", "medium")] {
            assert!(
                try_build(
                    "setOption",
                    vec!["thr_1".into(), option.into(), value.into()],
                )
                .is_ok(),
                "{option}={value} is safe"
            );
        }
        for value in [
            "approve_all",
            "approve-all",
            "bypassPermissions",
            "full-access",
            "yolo",
            "APPROVE_ALL",
            " approve_all ",
            "approve__all",
            "  Bypass_Permissions  ",
            "FULL ACCESS",
            "  YoLo ",
        ] {
            let refused = try_build(
                "setOption",
                vec!["thr_1".into(), "mode".into(), value.into()],
            );
            let error = refused.expect_err(value);
            assert_eq!(error.kind(), Some("invalid"), "{value}: {error}");
            assert!(error.message().contains(value), "{value}: {error}");
        }
    }

    #[test]
    fn start_again_names_the_thread() {
        let op = build("startAgain", vec!["thr_1".into()]);
        assert!(
            matches!(op, kg_domain::Op::Thread(kg_domain::ThreadOp::StartAgain { id }) if id.0 == "thr_1")
        );
    }

    #[test]
    fn send_if_idle_defaults_and_options() {
        let bare = build("sendIfIdle", vec!["thr_1".into(), "hi".into()]);
        assert!(
            matches!(bare, kg_domain::Op::Thread(kg_domain::ThreadOp::SendIfIdle { id, text, queue_if_busy }) if id.0 == "thr_1" && text == "hi" && !queue_if_busy)
        );
        let queued = build(
            "sendIfIdle",
            vec!["thr_1".into(), "hi".into(), json!({ "queueIfBusy": true })],
        );
        assert!(
            matches!(queued, kg_domain::Op::Thread(kg_domain::ThreadOp::SendIfIdle { id, queue_if_busy: true, .. }) if id.0 == "thr_1")
        );
        let null = build("sendIfIdle", vec!["thr_1".into(), "hi".into(), json!(null)]);
        assert!(matches!(
            null,
            kg_domain::Op::Thread(kg_domain::ThreadOp::SendIfIdle {
                queue_if_busy: false,
                ..
            })
        ));
        assert!(
            try_build(
                "sendIfIdle",
                vec!["thr_1".into(), "hi".into(), json!({ "other": true })],
            )
            .is_err()
        );
    }

    #[test]
    fn reparent_sets_and_clears_the_parent() {
        let set = build("reparent", vec!["thr_1".into(), "thr_2".into()]);
        assert!(
            matches!(set, kg_domain::Op::Thread(kg_domain::ThreadOp::SetParent { id, parent_thread_id: Some(parent) }) if id.0 == "thr_1" && parent.0 == "thr_2")
        );
        let clear = build("reparent", vec!["thr_1".into(), json!(null)]);
        assert!(
            matches!(clear, kg_domain::Op::Thread(kg_domain::ThreadOp::SetParent { id, parent_thread_id: None }) if id.0 == "thr_1")
        );
        let missing = build("reparent", vec!["thr_1".into()]);
        assert!(
            matches!(missing, kg_domain::Op::Thread(kg_domain::ThreadOp::SetParent { id, parent_thread_id: None }) if id.0 == "thr_1")
        );
    }

    #[test]
    fn pending_interactions_reads_the_thread() {
        let op = build("pendingInteractions", vec!["thr_1".into()]);
        assert!(
            matches!(op, kg_domain::Op::Thread(kg_domain::ThreadOp::Interactions { id }) if id.0 == "thr_1")
        );
    }
}
