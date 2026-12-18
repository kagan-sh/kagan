use std::path::{Path, PathBuf};

use kg_domain::{Plugin, PluginId};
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
