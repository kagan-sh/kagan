use std::path::{Path, PathBuf};

use gpui::TestAppContext;
use kg_core::Workspace;
use kg_domain::{Op, OpError, OpResult, Plugin, PluginId, PluginOp};
use serde_json::{Value, json};

pub(in crate::tests) fn plugin(id: &str, root: PathBuf, approved: Value) -> Plugin {
    Plugin {
        id: PluginId(id.into()),
        source: root.display().to_string(),
        root,
        commit: None,
        enabled: true,
        approved,
        skills: Vec::new(),
        error: None,
        note: None,
        state: None,
    }
}

pub(in crate::tests) fn insert_plugin(data: &Path, plugin: &Plugin) -> kg_store::Store {
    let mut plugin = plugin.clone();
    plugin.approved = kg_plugins::fixture_approved(&plugin.root, data, plugin.approved);
    let store = kg_store::Store::open(data.join("kagan.sqlite3")).unwrap();
    store.insert_plugin(&plugin).unwrap();
    store
}

pub(in crate::tests) fn write_plugin_files(root: &Path, manifest: &Value, entry: &str) {
    std::fs::create_dir_all(root).unwrap();
    std::fs::write(root.join("kagan.json"), manifest.to_string()).unwrap();
    std::fs::write(root.join("main.js"), entry).unwrap();
}

pub(in crate::tests) fn write_plugin(
    data: &Path,
    folder: &str,
    manifest: &Value,
    entry: &str,
) -> kg_store::Store {
    // A folder setting is a power the person approves at install: the grant names it.
    let folders: Value = manifest["settings"]
        .as_object()
        .map_or(json!({}), |settings| {
            settings
                .iter()
                .filter(|(_, setting)| setting["type"] == "folder")
                .map(|(key, setting)| (key.clone(), setting["title"].clone()))
                .collect()
        });
    let root = data.join(folder);
    write_plugin_files(&root, manifest, entry);
    let id = manifest["id"].as_str().unwrap().to_owned();
    insert_plugin(
        data,
        &plugin(
            &id,
            root,
            json!({"powers": {}, "downloads": {}, "folders": folders}),
        ),
    )
}

pub(in crate::tests) fn install_plugin(
    cx: &mut TestAppContext,
    source: &str,
) -> kg_core::RuntimeTask<Result<OpResult, OpError>> {
    let source = source.to_owned();
    cx.update(|cx| {
        Workspace::dispatch(
            Op::Plugin(PluginOp::Install {
                source,
                plugin: None,
                thread_id: None,
            }),
            cx,
        )
    })
}

pub(in crate::tests) fn command_plugin_source(imports: &str, setup: &str, handle: &str) -> String {
    format!(
        "import {{ fail, next, reply }} from \"kagan/jobs\";\n{imports}{setup}    (async () => {{\n      for (;;) {{\n        const job = await next();\n        handle(job).then(\n          (value) => reply(job.id, value),\n          (error) => fail(job.id, String(error)),\n        );\n      }}\n    }})();\n\nasync function handle(job) {{\n  if (job.kind !== \"command\") throw new Error(`Unknown job ${{job.kind}}`);\n{handle}}}\n"
    )
}
