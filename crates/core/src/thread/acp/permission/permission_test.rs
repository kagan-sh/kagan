use std::path::PathBuf;

use kg_domain::{ToolCall, ToolKind};

use super::super::event::AcpEvent;
use super::super::proto::{Message, Responder};
use super::super::wire::{
    PermissionOption, PermissionOptionId, PermissionOptionKind, RequestPermissionRequest,
    ToolCallUpdate, ToolCallUpdateFields,
};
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
        '\'', '\u{2018}', '\u{2019}', '\u{201a}', '\u{201b}', '\u{201c}', '\u{201d}', '\u{201e}',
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

fn request(name: &str) -> RequestPermissionRequest {
    RequestPermissionRequest {
        _session_id: "ses_1".into(),
        tool_call: ToolCallUpdate {
            id: "call_1".into(),
            fields: ToolCallUpdateFields {
                name: Some(name.into()),
                ..ToolCallUpdateFields::default()
            },
        },
        options: options(),
    }
}

fn selected(message: &Message, option: &str) {
    let Message::Response { result, .. } = message else {
        panic!("a response");
    };
    let value = serde_json::to_value(result.as_ref().unwrap()).unwrap();
    assert_eq!(value["outcome"]["outcome"], "selected");
    assert_eq!(value["outcome"]["optionId"], option);
}

#[test]
fn approve_all_auto_allows_future_requests() {
    let mut asking = Asking::default();
    assert!(!asking.set_approve_all(true));
    let (responder, mut responses) = Responder::test_pair();
    let (events, received) = async_channel::unbounded();
    futures::executor::block_on(asking.ask(request("bash"), responder, &events));
    assert!(received.try_recv().is_err());
    let response = responses.try_recv().unwrap();
    selected(&response, "allow_always");
}

#[test]
fn approve_all_drains_queued_requests() {
    let mut asking = Asking::default();
    let (responder, mut responses) = Responder::test_pair();
    let (events, received) = async_channel::unbounded();
    futures::executor::block_on(asking.ask(request("bash"), responder, &events));
    assert!(matches!(
        received.try_recv().unwrap(),
        AcpEvent::Permission { .. }
    ));
    assert!(asking.set_approve_all(true));
    let response = responses.try_recv().unwrap();
    selected(&response, "allow_always");
    assert!(!asking.set_approve_all(false));
}
