use super::{check_plugin, plugin_dir};

fn source(body: &str) -> String {
    if body.contains("export default") {
        body.to_owned()
    } else {
        format!("{body}\nexport default class Plugin {{}}\n")
    }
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
    accepted(
        "import * as threads from \"kagan/threads\";\nexport default class Plugin { init() { threads.spawn({ projectId: \"prj_1\", program: \"sh\", link: \"acp\", options: { model: \"opus\" }, prompt: \"hi\", quiet: true, environment: { kind: \"project-default\" } }); threads.startAgain(\"thr_1\"); } }",
    );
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
