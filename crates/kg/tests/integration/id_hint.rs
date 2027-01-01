use serde_json::Value;

use crate::common::assert_json_error;
use crate::helpers::kg_bin;

fn kg(args: &[&str]) -> std::io::Result<std::process::Output> {
    kg_bin().args(args).output()
}

#[test]
fn a_missing_thread_id_prints_a_hint() {
    let output = kg(&["thread", "get", "--json"]).unwrap();
    assert!(!output.status.success());
    let value: Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "{error}; status={:?}; stderr={}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        )
    });
    assert_json_error(&value, "invalid", "set KG_THREAD_ID, or pass the id");

    let project: Value =
        serde_json::from_slice(&kg(&["project", "get", "--json"]).unwrap().stdout).unwrap();
    assert_eq!(
        project["error"]["hint"],
        "set KG_PROJECT_ID, or pass the id"
    );
    let environment: Value =
        serde_json::from_slice(&kg(&["environment", "get", "--json"]).unwrap().stdout).unwrap();
    assert_eq!(
        environment["error"]["hint"],
        "set KG_ENVIRONMENT_ID, or pass the id"
    );

    let run: Value =
        serde_json::from_slice(&kg(&["--json", "thread", "run"]).unwrap().stdout).unwrap();
    assert_eq!(run["error"]["kind"], "invalid");
    assert!(run["error"].get("hint").is_none(), "{run}");
    assert!(run.get("ok").is_none());
}

#[test]
fn a_missing_plugin_name_gives_an_example() {
    let output = kg(&["plugin", "new"]).unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("Try: kg plugin new hello"),
        "status={:?}; stderr={stderr}",
        output.status
    );
}

#[test]
fn a_missing_id_prints_a_hint_line_on_stderr() {
    let output = kg(&["thread", "get"]).unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("hint: set KG_THREAD_ID, or pass the id"),
        "stderr={stderr}"
    );
}

#[test]
fn mcp_missing_thread_prefills_from_env_or_points_to_status() {
    let prefilled = kg_bin()
        .args(["mcp", "--json"])
        .env("KG_THREAD_ID", "thr_99")
        .output()
        .unwrap();
    assert!(!prefilled.status.success());
    let value: Value = serde_json::from_slice(&prefilled.stdout).unwrap();
    assert_eq!(value["error"]["hint"], "run `kg mcp --thread thr_99`");

    let plain = kg_bin()
        .args(["mcp"])
        .env("KG_THREAD_ID", "thr_99")
        .output()
        .unwrap();
    assert!(!plain.status.success());
    let stderr = String::from_utf8_lossy(&plain.stderr);
    assert!(
        stderr.contains("hint: run `kg mcp --thread thr_99`"),
        "stderr={stderr}"
    );

    let unset = kg(&["mcp", "--json"]).unwrap();
    assert!(!unset.status.success());
    let value: Value = serde_json::from_slice(&unset.stdout).unwrap();
    assert_eq!(
        value["error"]["hint"],
        "pass --thread <ID> (find it via `kg status --json`)"
    );
}

#[test]
fn unknown_subcommand_and_misspelled_flag_print_nearest_suggestion_hint() {
    let sub = kg(&["thread", "stats", "--json"]).unwrap();
    assert!(!sub.status.success());
    let sub_json: Value = serde_json::from_slice(&sub.stdout).unwrap();
    let sub_hint = sub_json["error"]["hint"].as_str().unwrap_or("");
    assert!(
        sub_hint.starts_with("did you mean `kg thread "),
        "sub_json={sub_json}"
    );

    let flag = kg(&["thread", "list", "--archivedd", "--json"]).unwrap();
    assert!(!flag.status.success());
    let flag_json: Value = serde_json::from_slice(&flag.stdout).unwrap();
    assert_eq!(flag_json["error"]["hint"], "did you mean `--archived`?");

    let flag_plain = kg(&["thread", "list", "--archivedd"]).unwrap();
    assert!(!flag_plain.status.success());
    let stderr = String::from_utf8_lossy(&flag_plain.stderr);
    assert!(
        stderr.contains("hint: did you mean `--archived`?"),
        "stderr={stderr}"
    );

    let top = kg(&["--json", "projcts"]).unwrap();
    assert!(!top.status.success());
    let top_json: Value = serde_json::from_slice(&top.stdout).unwrap();
    let message = top_json["error"]["message"].as_str().unwrap_or("");
    assert!(
        message.contains("Did you mean `kg project`?"),
        "top_json={top_json}"
    );
}

#[test]
fn a_mistyped_top_level_command_never_starts_an_app() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let socket = dir.path().join("kg.sock");
    let output = kg_bin()
        .args(["--json", "projcts"])
        .env("KG_DATA_DIR", &data)
        .env("KG_SOCKET", &socket)
        .env_remove("KG_NO_START")
        .output()
        .unwrap();
    assert!(!output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout).unwrap();
    let message = json["error"]["message"].as_str().unwrap_or("");
    assert!(
        message.contains("Did you mean `kg project`?"),
        "json={json}"
    );
    if data.exists() {
        let _ = kg_bin()
            .args(["--json", "window", "quit"])
            .env("KG_DATA_DIR", &data)
            .env("KG_SOCKET", &socket)
            .env("KG_NO_START", "1")
            .output();
    }
    assert!(
        !data.exists(),
        "the typo started an app: {}",
        data.display()
    );
}
