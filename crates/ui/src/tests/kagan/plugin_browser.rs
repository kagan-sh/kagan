//! A plugin with the browser area adds no panel, its plus menu lists one Browser, and its browser
//! calls reach the Browser's one session, which answers with the documented no-session refusal.

use std::path::Path;
use std::time::{Duration, Instant};

use gpui_kit::AppContext as _;
use gpui_kit::TestAppContext;
use kg_core::Workspace;
use kg_domain::{Op, OpError, OpResult, Plugin, PluginId, ThreadOp};
use serde_json::json;

use crate::tests::kagan::{
    click, open_panel_menu, open_with_plugins_then, present, run_shell, show_panels, shows,
};

const DRIVE: &str = "dev.test.drive";

fn install_drive(data: &Path) {
    let root = data.join("drive");
    std::fs::create_dir(&root).unwrap();
    let manifest = json!({
        "id": DRIVE,
        "name": "Drive",
        "version": "1.0.0",
        "kagan": ">=0.1.0",
        "entry": "main.js",
        "instructions": "Open the Browser tab.",
        "powers": { "areas": ["browser"] },
        "tools": [{
            "name": "drive",
            "description": "Read the Browser tab's page",
            "input": "schemas/any.json",
            "scope": "all"
        }]
    });
    std::fs::write(root.join("kagan.json"), manifest.to_string()).unwrap();
    std::fs::write(
        root.join("main.js"),
        r#"import { View } from "gpui-kit";
import { next, reply } from "kagan/jobs";
import * as browser from "kagan/browser";
export default class Plugin extends View {
  init(_props, cx) {
    cx.spawn(async () => {
      for (;;) {
        const job = await next();
        try {
          if (job.name !== "drive") {
            reply(job.id, { text: "skip" });
            continue;
          }
          const view = await browser.status(job.threadId);
          reply(job.id, { text: JSON.stringify(view) });
        } catch (error) {
          reply(job.id, { text: String(error), isError: true });
        }
      }
    });
  }
  render() { return "drive"; }
}
"#,
    )
    .unwrap();
    std::fs::create_dir(root.join("schemas")).unwrap();
    std::fs::write(root.join("schemas/any.json"), r#"{"type":"object"}"#).unwrap();
    let store = kg_store::Store::open(data.join("kagan.sqlite3")).unwrap();
    store
        .insert_plugin(&Plugin {
            id: PluginId(DRIVE.into()),
            source: root.display().to_string(),
            root,
            commit: None,
            enabled: true,
            approved: json!({
                "powers": { "areas": ["browser"] },
                "downloads": {},
                "folders": {}
            }),
            skills: Vec::new(),
            error: None,
        })
        .unwrap();
}

fn browser_labels(cx: &mut TestAppContext, window: gpui_kit::AnyWindowHandle) -> Vec<String> {
    cx.update_window(window, |_, window, cx| {
        crate::ui_dispatch::render_frame(window, cx);
        crate::ui_dispatch::snapshot(window, 0)
            .elements
            .into_iter()
            .filter(|element| element.visible && element.label.as_deref() == Some("Browser"))
            .map(|element| element.id)
            .collect()
    })
    .unwrap()
}

fn with_sh(cx: &mut TestAppContext) {
    let path = std::env::var_os("PATH").unwrap_or_default();
    cx.update(|cx| {
        Workspace::global(cx).update(cx, |workspace, _| {
            workspace.use_program_environment(
                std::path::Path::new(&path),
                std::path::Path::new("/bin/sh"),
            );
        });
    });
}

fn answer(cx: &mut TestAppContext, op: Op) -> Result<OpResult, OpError> {
    let task = cx.update(|cx| Workspace::dispatch(op, cx));
    let (sender, receive) = async_channel::bounded(1);
    cx.foreground_executor()
        .spawn(async move {
            let _ = sender.send(task.await).await;
        })
        .detach();
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(12) {
        cx.run_until_parked();
        if let Ok(result) = receive.try_recv() {
            return result;
        }
        std::thread::sleep(Duration::from_millis(20));
        if start.elapsed() > Duration::from_secs(8) {
            cx.executor().advance_clock(Duration::from_millis(200));
        }
    }
    panic!("the browser call did not answer");
}

#[gpui_kit::test]
fn a_plugin_with_the_browser_area_adds_no_panel_and_reaches_the_session(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_drive);
    with_sh(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    show_panels(cx, window);
    open_panel_menu(cx, window);
    assert!(present(cx, window, "right-add-browser"));
    {
        let labels = browser_labels(cx, window);
        assert_eq!(labels.len(), 1, "{labels:?}");
        assert!(
            labels[0].contains("right-add-browser"),
            "the plus menu should list one Browser: {labels:?}"
        );
    }
    cx.dispatch_action(window, gpui_kit::base::actions::Cancel);
    cx.run_until_parked();

    // A test window has no native page, so this verb is answered by the tab rather than by a page.
    let OpResult::ToolReply { text, is_error } = answer(
        cx,
        Op::Thread(ThreadOp::CallTool {
            id: id.clone(),
            name: "drive".into(),
            input: json!({}),
        }),
    )
    .unwrap() else {
        panic!("tool reply");
    };
    assert!(is_error, "{text}");
    assert!(
        text.contains("no browser session; run kg browser open <url> first"),
        "{text}"
    );
    assert!(!shows(cx, window, "browser-driven"));
}
