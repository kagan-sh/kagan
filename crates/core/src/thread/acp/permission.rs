use std::collections::{HashSet, VecDeque};

use kg_domain::{ToolCall, ToolKind, split_program};

use super::event::AcpEvent;
use super::map;
use super::proto::Responder;
use super::wire::{
    PermissionOption, PermissionOptionId, PermissionOptionKind, RequestPermissionOutcome,
    RequestPermissionRequest, RequestPermissionResponse, SelectedPermissionOutcome,
};

const KAGAN_MCP_PREFIX: &str = "mcp__kagan__";
const KG_SHELL_SYNTAX: &[char] = &[';', '|', '&', '>', '<', '`', '\n', '\r'];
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
            "run",
            "send",
            "input",
            "paste",
            "stop",
            "cancel",
            "start-again",
            "option",
            "wait",
            "wait-event",
            "ask",
        ],
    ),
    ("environment", &["get", "list", "status", "diff"]),
    ("project", &["get", "list"]),
    ("usage", &["show"]),
    ("preference", &["get"]),
    ("plugin", &["list"]),
];

#[derive(Default)]
pub(super) struct Asking {
    queue: VecDeque<Held>,
    grants: HashSet<(Option<ToolKind>, String)>,
}

struct Held {
    answer: async_channel::Receiver<crate::workspace::Reply>,
    responder: Responder,
    grant_key: Option<(Option<ToolKind>, String)>,
    allow_always_ids: Vec<String>,
}

impl Asking {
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
        if let Some(allow_id) = self.auto_allow_option(&tool, grant_key.as_ref(), &request.options)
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
        });
    }

    fn auto_allow_option(
        &self,
        tool: &ToolCall,
        grant_key: Option<&(Option<ToolKind>, String)>,
        options: &[PermissionOption],
    ) -> Option<String> {
        let is_kagan_mcp = tool
            .name
            .as_deref()
            .is_some_and(|name| name.starts_with(KAGAN_MCP_PREFIX));
        let is_safe_kg = is_safe_kg_call(tool);
        let granted = grant_key.is_some_and(|key| self.grants.contains(key));
        if is_kagan_mcp || is_safe_kg || granted {
            allow_option(options)
        } else {
            None
        }
    }
}

fn is_safe_kg_call(tool: &ToolCall) -> bool {
    matches!(tool.kind, None | Some(ToolKind::Execute))
        && command_text(tool.input.as_ref()).is_some_and(is_safe_kg_command)
}

fn command_text(input: Option<&serde_json::Value>) -> Option<&str> {
    ["CommandLine", "command", "cmd"]
        .into_iter()
        .find_map(|key| input?.get(key)?.as_str())
}

fn is_safe_kg_command(command: &str) -> bool {
    if command.contains(KG_SHELL_SYNTAX) || command.contains("$(") {
        return false;
    }
    let Ok((program, args)) = split_program(command) else {
        return false;
    };
    let name = program.rsplit(['/', '\\']).next().unwrap_or_default();
    if !(name.eq_ignore_ascii_case("kg") || name.eq_ignore_ascii_case("kg.exe")) {
        return false;
    }
    let mut words = args
        .iter()
        .map(String::as_str)
        .filter(|word| !word.starts_with('-'));
    let (Some(top), Some(sub)) = (words.next(), words.next()) else {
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
mod tests {
    use kg_domain::{ToolCall, ToolKind};

    use super::super::wire::{PermissionOption, PermissionOptionId, PermissionOptionKind};
    use super::{Asking, grant_key};

    fn options() -> Vec<PermissionOption> {
        vec![
            PermissionOption::new(
                PermissionOptionId::new("allow_once"),
                "Allow once",
                PermissionOptionKind::AllowOnce,
            ),
            PermissionOption::new(
                PermissionOptionId::new("allow_always"),
                "Allow for session",
                PermissionOptionKind::AllowAlways,
            ),
        ]
    }

    fn call(name: &str, kind: Option<ToolKind>) -> ToolCall {
        ToolCall {
            id: "call_1".into(),
            name: Some(name.into()),
            kind,
            title: None,
            status: None,
            input: None,
            output: None,
            diff: Vec::new(),
            locations: Vec::new(),
            approval: None,
        }
    }

    #[test]
    fn auto_allows_kagan_mcp_and_caches_session_grants() {
        let mut asking = Asking::default();
        let opts = options();

        let mcp_call = call("mcp__kagan__thread_list", Some(ToolKind::Other));
        assert_eq!(
            asking.auto_allow_option(&mcp_call, grant_key(&mcp_call).as_ref(), &opts),
            Some("allow_once".into())
        );

        let bash_call = call("bash", Some(ToolKind::Execute));
        let key = grant_key(&bash_call).unwrap();
        assert_eq!(
            asking.auto_allow_option(&bash_call, Some(&key), &opts),
            None
        );

        asking.grants.insert(key.clone());
        assert_eq!(
            asking.auto_allow_option(&bash_call, Some(&key), &opts),
            Some("allow_once".into())
        );
    }

    fn command_call(command: &str, kind: Option<ToolKind>) -> ToolCall {
        ToolCall {
            input: Some(serde_json::json!({ "CommandLine": command })),
            ..call("bash", kind)
        }
    }

    fn auto_allows(asking: &Asking, opts: &[PermissionOption], call: &ToolCall) -> bool {
        asking.auto_allow_option(call, grant_key(call).as_ref(), opts) == Some("allow_once".into())
    }

    #[test]
    fn auto_allows_safe_single_kg_commands() {
        let asking = Asking::default();
        let opts = options();
        for command in [
            "kg thread events thr_1 --json",
            "kg thread list --json",
            "/Applications/kagan.app/Contents/MacOS/kg usage show --json",
            "C:/kagan/kg.exe thread list",
            "kg --json project get proj_1",
        ] {
            assert!(
                auto_allows(
                    &asking,
                    &opts,
                    &command_call(command, Some(ToolKind::Execute))
                ),
                "{command}"
            );
        }
        assert!(auto_allows(
            &asking,
            &opts,
            &command_call("kg thread list", None)
        ));
    }

    #[test]
    fn refuses_chained_and_unsafe_kg_commands() {
        let asking = Asking::default();
        let opts = options();
        for command in [
            "kg thread list && rm -rf /",
            "kg thread list; id",
            "kg thread list | cat",
            "kg thread list > /tmp/x",
            "kg thread list < /tmp/x",
            "kg thread list $(whoami)",
            "kg thread list `whoami`",
            "kg thread list\nrm -rf /",
            "kg thread list\rrm -rf /",
            "kg thread delete thr_1",
            "kg project remove proj_1",
            "kg thread delete-archived thr_1",
            "kg thread delete-archived-many",
            "kg host stop",
            "kg quit",
            "rm -rf /",
            "git push",
            "not-kg thread list",
        ] {
            assert!(
                !auto_allows(
                    &asking,
                    &opts,
                    &command_call(command, Some(ToolKind::Execute))
                ),
                "{command}"
            );
        }
    }

    #[test]
    fn kg_requires_execute_kind_and_structured_input() {
        let asking = Asking::default();
        let opts = options();
        assert!(!auto_allows(
            &asking,
            &opts,
            &command_call("kg thread list", Some(ToolKind::Edit))
        ));
        let titled = ToolCall {
            title: Some("kg thread list".into()),
            ..call("bash", Some(ToolKind::Execute))
        };
        assert!(!auto_allows(&asking, &opts, &titled));
    }
}
