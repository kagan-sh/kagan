use std::path::Path;

use gpui::{Role, TestAppContext};
use kg_domain::{ThreadId, ThreadStatus};
use serde_json::json;

use crate::tests::kagan::{
    click, hint_of, label, open_with_plugins_then, present, role_of, shows, value_of, wait_until,
};
use crate::tests::plugin::{insert_plugin, plugin, write_plugin_files};

const PLUGIN: &str = "dev.test.icons";
const PROMPT: &str = "prompt/dev.test.icons/improve";
const SHELF_ROW: &str = "surface-item-dev.test.icons-tool";
const STATUS_ITEM: &str = "activity-plugin-dev.test.icons";

const SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M4 12h16" stroke="currentColor"/></svg>"#;

fn install_icons(data: &Path) {
    let root = data.join("icons");
    let script = r#"import { next, reply } from "kagan/jobs";
import { setStatus } from "kagan/host";
setStatus("42%", { tone: "busy" });
(async () => {
  for (;;) {
    const job = await next();
    reply(job.id, null);
  }
})();
"#;
    let manifest = json!({
        "id": PLUGIN,
        "name": "Icons",
        "version": "1.0.0",
        "kagan": ">=0.27.0",
        "entry": "main.js",
        "instructions": "Draws custom icons in host chrome.",
        "powers": {},
        "commands": [
            {
                "id": "improve",
                "title": "Improve draft",
                "description": "Rewrites the draft",
                "when": "thread",
                "prompt": true,
                "icon": "icons/prompt.svg"
            },
            {
                "id": "refresh",
                "title": "Refresh usage",
                "when": "always",
                "icon": "icons/refresh.svg"
            }
        ],
        "ui": {
            "panels": [{
                "id": "tool",
                "title": "Icons tool",
                "web": "ui/index.html",
                "placement": "left",
                "icon": "icons/panel.svg"
            }],
            "status": {
                "title": "Usage",
                "command": "refresh",
                "icon": "icons/status.svg"
            }
        }
    });
    std::fs::create_dir_all(root.join("icons")).unwrap();
    std::fs::create_dir_all(root.join("ui")).unwrap();
    std::fs::write(root.join("ui/index.html"), "<p>icons</p>").unwrap();
    for name in ["prompt.svg", "refresh.svg", "panel.svg", "status.svg"] {
        std::fs::write(root.join("icons").join(name), SVG).unwrap();
    }
    write_plugin_files(&root, &manifest, script);
    insert_plugin(
        data,
        &plugin(
            PLUGIN,
            root,
            json!({
                "powers": {},
                "downloads": {},
                "folders": {},
                "status": "Usage",
                "status_command": { "id": "refresh", "title": "Refresh usage" }
            }),
        ),
    );
    let store = kg_store::Store::open(data.join("kagan.sqlite3")).unwrap();
    let id = ThreadId("thr_icons".into());
    store
        .put_thread(&crate::tests::kagan::acp_thread(
            id,
            "Icons chat",
            ThreadStatus::Idle,
        ))
        .unwrap();
}

#[gpui::test]
fn plugin_icons_draw_in_prompt_shelf_and_status_with_names_and_tooltips(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_icons);

    wait_until(cx, |cx| shows(cx, window, STATUS_ITEM));
    assert_eq!(role_of(cx, window, STATUS_ITEM), Some(Role::Button));
    assert_eq!(label(cx, window, STATUS_ITEM), "Usage");
    assert_eq!(value_of(cx, window, STATUS_ITEM).as_deref(), Some("42%"));
    let status_hint = hint_of(cx, window, STATUS_ITEM).unwrap_or_default();
    assert!(
        status_hint.contains("Refresh usage"),
        "status tooltip: {status_hint:?}"
    );

    click(cx, window, "plugins-door");
    wait_until(cx, |cx| shows(cx, window, SHELF_ROW));
    assert_eq!(label(cx, window, SHELF_ROW), "Icons tool");
    let shelf_hint = hint_of(cx, window, SHELF_ROW).unwrap_or_default();
    assert!(
        shelf_hint.contains("Icons tool in Icons"),
        "shelf tooltip: {shelf_hint:?}"
    );
    assert!(
        !present(cx, window, &format!("{SHELF_ROW}-initial")),
        "the panel icon replaced the letter fallback"
    );

    click(cx, window, "plugins-door");
    wait_until(cx, |cx| shows(cx, window, "thread-thr_icons"));
    click(cx, window, "thread-thr_icons");
    wait_until(cx, |cx| shows(cx, window, "chat-prompt"));
    click(cx, window, "chat-prompt");
    wait_until(cx, |cx| shows(cx, window, PROMPT));
    assert_eq!(role_of(cx, window, PROMPT), Some(Role::Button));
    assert_eq!(label(cx, window, PROMPT), "Improve draft");
    let prompt_hint = hint_of(cx, window, PROMPT).unwrap_or_default();
    assert!(
        prompt_hint.contains("Rewrites the draft"),
        "prompt tooltip: {prompt_hint:?}"
    );
}
