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
    ("usage", &["show"]),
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
        && command_text(tool.input.as_ref()).is_some_and(|command| is_safe_kg_command(command, cli))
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
