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
}

struct Held {
    answer: async_channel::Receiver<crate::workspace::Reply>,
    responder: Responder,
    grant_key: Option<(Option<ToolKind>, String)>,
    allow_always_ids: Vec<String>,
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
    use std::path::PathBuf;

    use kg_domain::{ToolCall, ToolKind};

    use super::super::wire::{PermissionOption, PermissionOptionId, PermissionOptionKind};
    use super::{Asking, grant_key, refuses_windows_quotes};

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

    fn asking_with_cli(cli: &str) -> Asking {
        Asking::with_cli(PathBuf::from(cli))
    }

    #[test]
    fn auto_allows_safe_single_kg_commands() {
        let asking = Asking::default();
        let opts = options();
        for command in [
            "kg thread events thr_1 --json",
            "kg thread list --json",
            "kg --json project get proj_1",
            "kg thread --json list",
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
        let configured = asking_with_cli("/Applications/kagan.app/Contents/MacOS/kg");
        assert!(auto_allows(
            &configured,
            &opts,
            &command_call(
                "/Applications/kagan.app/Contents/MacOS/kg usage show --json",
                Some(ToolKind::Execute)
            )
        ));
    }

    #[test]
    fn refuses_chained_and_unsafe_kg_commands() {
        let asking = Asking::default();
        let opts = options();
        for command in [
            "kg thread list && rm -rf /",
            "kg thread list --json; id",
            "kg thread list | cat",
            "kg thread list > /tmp/x",
            "kg thread list < /tmp/x",
            "kg thread list $(whoami)",
            "kg thread list `whoami`",
            r"kg thread list ${x:=$'a[\x24\x28id\x29]'} $[x]",
            r"kg thread list ${x:=$'*\x28e:id:\x29'} ${~x}",
            "kg thread list --connect 127.0.0.1:9999",
            "kg thread list --connect=127.0.0.1:9999",
            r"kg thread list --conn\ect 127.0.0.1:9999",
            "kg thread list {--connect,127.0.0.1:9999}",
            "kg thread list *",
            "kg thread list ?",
            "kg thread list [a]",
            concat!("kg thread list --conn^e", "ct 127.0.0.1:9999"),
            r#"kg thread rename thr_1 "x y"" --connect=127.0.0.1:9999 ""z""#,
            "kg thread list %VAR%",
            "kg thread list\nrm -rf /",
            "kg thread list\rrm -rf /",
            "kg thread list =(id)",
            "kg thread list *(e:id:)",
            "kg thread list (id)",
            "kg thread delete thr_1",
            "kg project remove proj_1",
            "kg thread delete-archived thr_1",
            "kg thread delete-archived-many",
            "kg thread run --program /tmp/x",
            "kg thread send thr_1 hi",
            "kg thread --connect list delete thr_1",
            "kg host stop",
            "kg quit",
            "rm -rf /",
            "git push",
            "not-kg thread list",
            "./kg thread list",
            "/tmp/evil/kg thread list",
            "A=/kg thread list",
            "/Applications/kagan.app/Contents/MacOS/kg usage show --json",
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
    fn refuses_single_and_curly_quotes_on_windows() {
        for quote in [
            '\'', '\u{2018}', '\u{2019}', '\u{201a}', '\u{201b}', '\u{201c}', '\u{201d}',
            '\u{201e}',
        ] {
            let command = format!("kg thread rename {quote}x --connect=127.0.0.1:9999 y{quote}");
            assert!(refuses_windows_quotes(&command), "{quote:?}");
        }
        assert!(!refuses_windows_quotes("kg thread rename thr_1 x --json"));
    }

    #[cfg(windows)]
    #[test]
    fn refuses_single_quoted_kg_command_on_windows() {
        let asking = Asking::default();
        let opts = options();
        for command in [
            "kg thread rename thr_1 'x y'",
            concat!(
                "kg thread list --con\u{201c}\u{201d}ne",
                "ct=127.0.0.1:9999"
            ),
        ] {
            let call = command_call(command, Some(ToolKind::Execute));
            assert!(!auto_allows(&asking, &opts, &call), "{command}");
        }
    }

    #[test]
    fn auto_allows_only_kg_environment_get() {
        let asking = Asking::default();
        let opts = options();
        assert!(auto_allows(
            &asking,
            &opts,
            &command_call("kg environment get env_1 --json", Some(ToolKind::Execute))
        ));
        for command in [
            "kg environment list",
            "kg environment status",
            "kg environment diff",
            "kg environment restore thr_1",
            "kg environment remove env_1",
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
    fn refuses_multiple_command_keys() {
        let asking = Asking::default();
        let opts = options();
        let multiple = ToolCall {
            input: Some(serde_json::json!({
                "CommandLine": "kg thread list",
                "command": "rm -rf /",
            })),
            ..call("bash", Some(ToolKind::Execute))
        };
        assert!(!auto_allows(&asking, &opts, &multiple));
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
