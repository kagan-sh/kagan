use super::{check_plugin, plugin_dir};

fn source(body: &str) -> String {
    body.to_owned()
}

fn checked(body: &str) -> String {
    let dir = plugin_dir();
    std::fs::write(dir.path().join("main.js"), source(body)).unwrap();
    check_plugin(dir.path()).unwrap_err().to_string()
}

fn accepted(body: &str) {
    let dir = plugin_dir();
    std::fs::write(dir.path().join("main.js"), source(body)).unwrap();
    check_plugin(dir.path()).unwrap();
}

#[test]
fn check_refuses_a_host_import_the_module_does_not_export() {
    let error = checked("import { onSettingsChanged } from \"kagan/host\";");
    assert!(
        error.contains("imports onSettingsChanged from \"kagan/host\""),
        "{error}"
    );
    assert!(error.contains("does not export it"), "{error}");

    let error = checked("import { onSettingsChanged as watch } from \"kagan/host\";");
    assert!(error.contains("onSettingsChanged"), "{error}");

    let error = checked(
        "import * as host from \"kagan/host\";\nexport default class Plugin { init() { host.onSettingsChanged(); } }",
    );
    assert!(error.contains("onSettingsChanged"), "{error}");
    assert!(error.contains("kagan/host"), "{error}");
}

#[test]
fn check_accepts_the_host_exports_and_ignores_a_mention_in_text() {
    accepted("import { log, settings, context, onContextChanged } from \"kagan/host\";");
    accepted(
        "// import { onSettingsChanged } from \"kagan/host\"\nconst text = \"import { onSettingsChanged } from \\\"kagan/host\\\"\";",
    );
}

#[test]
fn check_accepts_the_threads_spawn_fields_and_start_again() {
    let dir = plugin_dir();
    let path = dir.path().join("kagan.json");
    let mut manifest: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    manifest["powers"]["areas"] = serde_json::json!(["threads"]);
    std::fs::write(&path, manifest.to_string()).unwrap();
    std::fs::write(
        dir.path().join("main.js"),
        "import * as threads from \"kagan/threads\";\nexport default class Plugin { init() { threads.spawn({ projectId: \"prj_1\", program: \"sh\", link: \"acp\", options: { model: \"opus\" }, prompt: \"hi\", quiet: true, environment: { kind: \"project-default\" } }); threads.startAgain(\"thr_1\"); } }",
    )
    .unwrap();
    check_plugin(dir.path()).unwrap();
}

#[test]
fn check_refuses_a_gated_host_module_without_its_manifest_power() {
    for source in [
        "import { run } from \"kagan/process\";",
        "import * as process from \"kagan/process\";",
        "import \"kagan/process\";",
    ] {
        let error = checked(source);
        assert!(error.contains("kagan/process"), "{error}");
        assert!(error.contains("powers.areas"), "{error}");
        assert!(error.contains("process"), "{error}");
    }
    let error = checked("import { download } from \"kagan/downloads\";");
    assert!(error.contains("kagan/downloads"), "{error}");
    assert!(error.contains("powers.downloads"), "{error}");
    let error = checked("import * as sidecar from \"kagan/sidecar\";");
    assert!(error.contains("kagan/sidecar"), "{error}");
    assert!(error.contains("powers.sidecar"), "{error}");
}

#[test]
fn check_accepts_a_gated_host_module_when_the_power_is_declared() {
    let dir = plugin_dir();
    let path = dir.path().join("kagan.json");
    let mut manifest: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    manifest["powers"]["areas"] = serde_json::json!(["process"]);
    manifest["powers"]["run"] = serde_json::json!([{ "program": "sh" }]);
    std::fs::write(&path, manifest.to_string()).unwrap();
    std::fs::write(
        dir.path().join("main.js"),
        "import { run } from \"kagan/process\";\nexport default class Plugin { init() { run; } }",
    )
    .unwrap();
    check_plugin(dir.path()).unwrap();
}

#[test]
fn check_names_the_script_that_imports_a_missing_export() {
    let dir = plugin_dir();
    std::fs::create_dir_all(dir.path().join("ui")).unwrap();
    std::fs::write(
        dir.path().join("ui/panel.js"),
        "import { onSettingsChanged } from \"kagan/host\";\n",
    )
    .unwrap();
    let error = check_plugin(dir.path()).unwrap_err().to_string();
    assert!(error.contains("ui/panel.js"), "{error}");
    assert!(error.contains("onSettingsChanged"), "{error}");
}
