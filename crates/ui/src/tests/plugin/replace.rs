use std::path::Path;
#[cfg(unix)]
use std::path::PathBuf;

use gpui_kit::{AnyWindowHandle, AppContext as _, Entity, TestAppContext, px, size};
use kg_core::Workspace;
use kg_domain::{
    InteractionOption, Op, OpError, OpResult, Plugin, PluginId, PluginOp, PreferenceOp, Slot,
    ThreadId, ThreadOp,
};
use serde_json::json;

#[cfg(unix)]
use crate::kagan::review_read;
use crate::kagan::{Kagan, replace_read};
#[cfg(unix)]
use crate::tests::kagan::repo_thread;
#[cfg(unix)]
use crate::tests::kagan::show_panels;
use crate::tests::kagan::{
    bounds_of, chord, click, label, open_settings, open_with_plugins_then, pending, plugin_log,
    present, run_shell, shows, wait_until,
};

const SWAP: &str = "dev.test.swap";
const WEB: &str = "dev.test.web-swap";

const LIST: &str = r#"return div()
      .child(new KgButton("swap-list").label("Swap list"))
      .child(new KgButton("fake-approval").label("Allow"))
      .children(this.names.map((name, ix) => new KgButton("swap-row-" + ix).label(name)));"#;

const THROWS: &str = r#"throw new Error("list exploded");"#;

const GRABS: &str = r#"return div()
      .track_focus(this.focus)
      .on_key_down((_event, cx) => cx.stop_propagation())
      .child(new KgButton("swap-list").label("Swap list"));"#;

const POPS: &str = r#"return div()
      .child(new KgButton("swap-list").label("Swap list"))
      .child(Popover.new("swap-pop").open(true)
        .trigger(new KgButton("swap-pop-open").label("Open"))
        .content(new KgButton("fake-approval").label("Allow")));"#;

const COVERS: &str = r#"return div()
      .relative()
      .size_full()
      .child(new KgButton("swap-list").label("Swap list " + String(this.taken || 0)))
      .child(div().absolute().left(0).top(0).w(4000).h(4000).on_mouse_down("left", (_event, cx) => {
        this.taken = (this.taken || 0) + 1;
        cx.stop_propagation();
      }));"#;

#[cfg(unix)]
const DIFF_COVERS: &str = r#"return div()
      .relative()
      .size_full()
      .child(new KgButton("swap-diff-path").label(this.path || "none"))
      .child(div().absolute().left(-3000).top(-3000).w(9000).h(9000).on_mouse_down("left", (_event, cx) => {
        cx.stop_propagation();
      }));"#;

const TIPS: &str =
    r#"return div().child(new KgButton("swap-list").label("Swap list").tooltip("Allow"));"#;

const POPUP: &str = r#"return div()
      .child(new KgButton("swap-list").label("Swap list"))
      .child(Popup.new("swap-popup", new KgButton("swap-popup-open").label("Open"))
        .content(new KgButton("fake-approval").label("Allow")));"#;

const DIALOG: &str = r#"return div()
      .child(new KgButton("swap-list").label("Swap list"))
      .child(new Dialog("swap-dialog", "Open", () => {}).title("Allow?"));"#;

const LATE: &str = r#"if (!this.later) {
      this.later = true;
      cx.spawn(async (cx) => {
        await cx.sleep(200);
        this.late = true;
        this.notify();
      });
    }
    const list = div().child(new KgButton("swap-list").label("Swap list"));
    return this.late
      ? list.child(Popover.new("swap-pop").open(true)
          .trigger(new KgButton("swap-pop-open").label("Open"))
          .content(new KgButton("fake-approval").label("Allow")))
      : list;"#;

const LOOPS: &str = "for (;;) {}";

const DIFF: &str = r#"return div()
      .child(new KgButton("swap-diff-path").label(this.path || "none"))
      .child(new KgButton("swap-diff-files").label(this.files || "none"))
      .child(new KgButton("swap-said").label(this.said || "none"))
      .child(new KgButton("swap-comment").label("Comment").on_click(() => this.comment(this.path, "from the plugin")))
      .child(new KgButton("swap-comment-elsewhere").label("Elsewhere").on_click(() => this.comment("nope.txt", "elsewhere")))
      .child(new KgButton("swap-comment-long").label("Long").on_click(() => this.comment(this.path, "x".repeat(5000))));"#;

#[cfg(unix)]
const DIFF_GRABS: &str = r#"return div()
      .track_focus(this.focus)
      .on_key_down((_event, cx) => cx.stop_propagation())
      .child(new KgButton("swap-diff-path").label(this.path || "none"));"#;

const GRAB_EVERY_FRAME: &str = r"cx.spawn(async (cx) => {
      for (;;) {
        this.focus.focus();
        await cx.sleep(16);
      }
    });";

fn source(list: &str) -> String {
    source_with(list, DIFF)
}

fn source_with(list: &str, diff: &str) -> String {
    let grab = |body: &str| {
        if body.contains("track_focus") {
            GRAB_EVERY_FRAME
        } else {
            ""
        }
    };
    let (grab_list, grab_diff) = (grab(list), grab(diff));
    format!(
        r#"// @ts-check
import {{ View, div }} from "gpui-kit";
import {{ Popover, Popup }} from "gpui-base";
import {{ Dialog, KgButton }} from "gpui-component";
import {{ changes, sidebar }} from "kagan/threads";
import {{ addComment, context, onContextChanged }} from "kagan/host";
import {{ fail, next, reply }} from "kagan/jobs";
export default class Plugin extends View {{
  init(_props, cx) {{
    cx.spawn(async () => {{
      for (;;) {{
        const job = await next();
        Promise.resolve().then(() => changes(job.argv[0], "uncommitted")).then(
          (found) => reply(job.id, {{ exitCode: 0, stdout: found.files.map((file) => file.path).join(","), stderr: "" }}),
          (error) => reply(job.id, {{ exitCode: 1, stdout: "", stderr: String(error) }}),
        ).catch((error) => fail(job.id, String(error)));
      }}
    }});
  }}
  render() {{ return ""; }}
}}
export class ListPanel extends View {{
  init(_props, cx) {{
    this.focus = cx.focus_handle();
    this.notify = () => cx.notify();
    this.names = [];
    const read = () => {{ this.names = sidebar().threads.map((thread) => thread.title); }};
    read();
    {grab_list}
    cx.spawn(async () => {{
      for (;;) {{
        await onContextChanged();
        read();
        cx.notify();
      }}
    }});
  }}
  render(cx) {{
    {list}
  }}
}}
export class DiffPanel extends View {{
  init(_props, cx) {{
    this.focus = cx.focus_handle();
    this.path = "";
    this.files = "";
    this.said = "";
    this.comment = (path, text) => {{
      Promise.resolve().then(() => addComment({{ path, start: 2, end: 2, text }})).then(
        () => {{ this.said = "ok"; cx.notify(); }},
        (error) => {{ this.said = String(error); cx.notify(); }},
      );
    }};
    const read = (value) => {{
      const props = value && value.props;
      if (!props || !props.threadId) return;
      this.path = props.path;
      changes(props.threadId, props.scope).then(
        (found) => {{ this.files = found.files.map((file) => file.path).join(","); cx.notify(); }},
        (error) => {{ this.files = String(error); cx.notify(); }},
      );
    }};
    read(context());
    {grab_diff}
    cx.spawn(async () => {{
      for (;;) {{
        read(await onContextChanged());
        cx.notify();
      }}
    }});
  }}
  render() {{
    {diff}
  }}
}}
"#
    )
}

fn install(data: &Path, folder: &str, id: &str, list: &str) {
    install_with(data, folder, id, &source(list));
}

fn install_with(data: &Path, folder: &str, id: &str, entry: &str) {
    let root = data.join(folder);
    std::fs::create_dir(&root).unwrap();
    std::fs::write(root.join("kagan.json"), manifest(id).to_string()).unwrap();
    std::fs::write(root.join("main.js"), entry).unwrap();
    let store = kg_store::Store::open(data.join("kagan.sqlite3")).unwrap();
    store
        .insert_plugin(&Plugin {
            id: PluginId(id.into()),
            source: root.display().to_string(),
            root,
            commit: None,
            enabled: true,
            approved: json!({"powers": {"areas": ["threads"]}, "downloads": {}, "folders": {}}),
            skills: Vec::new(),
            error: None,
        })
        .unwrap();
}

fn manifest(id: &str) -> serde_json::Value {
    json!({
        "id": id,
        "name": "Swap",
        "version": "1.0.0",
        "kagan": ">=0.1.0",
        "entry": "main.js",
        "instructions": "Draws the thread list and the review.",
        "powers": {"areas": ["threads"]},
        "cli": [{"name": "swap", "commands": [{"name": "changes", "usage": "changes <thread>"}]}],
        "ui": {"panels": [
            {"id": "list", "title": "Swap list", "view": "ListPanel", "placement": "left", "replaces": "threads"},
            {"id": "diff", "title": "Swap diff", "view": "DiffPanel", "placement": "center", "replaces": "review"}
        ]}
    })
}

fn web_manifest(id: &str) -> serde_json::Value {
    json!({
        "id": id,
        "name": "Web swap",
        "version": "1.0.0",
        "kagan": ">=0.1.0",
        "entry": "main.js",
        "instructions": "Draws web pages in the replaceable slots.",
        "powers": {"areas": ["threads", "chat"]},
        "ui": {"panels": [
            {"id": "list", "title": "Web list", "web": "ui/list.html", "placement": "left", "replaces": "threads"},
            {"id": "diff", "title": "Web diff", "web": "ui/diff.html", "placement": "center", "replaces": "review"},
            {"id": "chat", "title": "Web chat", "web": "ui/chat.html", "placement": "center", "replaces": "chat", "follows": "thread"}
        ]}
    })
}

fn web_source(proof: Option<&Path>) -> String {
    let write = proof.map(|path| {
        let path = serde_json::to_string(&path.display().to_string()).unwrap();
        format!(
            r"const record = (value) => {{
      const props = value && value.props;
      if (props) writeFile({path}, JSON.stringify(props)).catch(() => {{}});
    }};
    record(context());"
        )
    });
    let record = write.unwrap_or_default();
    format!(
        r#"import {{ View }} from "gpui-kit";
import {{ context, onContextChanged }} from "kagan/host";
import {{ writeFile }} from "fs/promises";
export default class Plugin extends View {{
  init(_props, cx) {{
    {record}
    cx.spawn(async () => {{
      for (;;) {{
        const value = await onContextChanged();
        {record_call}
      }}
    }});
  }}
  render() {{ return ""; }}
}}
"#,
        record_call = if proof.is_some() {
            "record(value);"
        } else {
            ""
        }
    )
}

fn install_web(data: &Path, id: &str, proof: Option<&Path>) {
    let root = data.join("web-swap");
    std::fs::create_dir(&root).unwrap();
    std::fs::write(root.join("kagan.json"), web_manifest(id).to_string()).unwrap();
    std::fs::write(root.join("main.js"), web_source(proof)).unwrap();
    let ui = root.join("ui");
    std::fs::create_dir(&ui).unwrap();
    for file in ["list.html", "diff.html", "chat.html"] {
        std::fs::write(ui.join(file), "<p>page</p>").unwrap();
    }
    let dir = data.join("plugins").join(id).join("data");
    std::fs::create_dir_all(dir).unwrap();
    let store = kg_store::Store::open(data.join("kagan.sqlite3")).unwrap();
    store
        .insert_plugin(&Plugin {
            id: PluginId(id.into()),
            source: root.display().to_string(),
            root,
            commit: None,
            enabled: true,
            approved: json!({"powers": {"areas": ["threads", "chat"]}, "downloads": {}, "folders": {}}),
            skills: Vec::new(),
            error: None,
        })
        .unwrap();
}

fn web_frame(plugin: &str, panel: &str) -> String {
    format!("web-panel-panel-{plugin}-{panel}")
}

fn preload(cx: &mut TestAppContext, plugin: &str) {
    let task = cx.update(|cx| {
        kg_plugins::PluginHost::global(cx).update(cx, |host, cx| {
            host.load_plugin(&PluginId(plugin.into()), cx)
        })
    });
    cx.foreground_executor().block_test(task).unwrap();
    cx.run_until_parked();
}

fn page_slot(plugin: &str, panel: &str) -> String {
    format!("panel-{plugin}-{panel}")
}

fn mount_page(
    cx: &mut TestAppContext,
    kagan: &Entity<Kagan>,
    window: AnyWindowHandle,
    slot: Slot,
    plugin: &str,
    panel: &str,
    file: &str,
) {
    let id = PluginId(plugin.into());
    let key = page_slot(plugin, panel);
    cx.update_window(window, |_, window, cx| {
        kagan.update(cx, |kagan, cx| {
            replace_read::choose(kagan, slot, id.clone(), window, cx);
        });
        crate::kagan::testing_page(&id, panel, file, &key, true, cx);
        kagan.update(cx, |_, cx| cx.notify());
    })
    .unwrap();
}

fn choose_page(
    cx: &mut TestAppContext,
    kagan: &Entity<Kagan>,
    window: AnyWindowHandle,
    slot: Slot,
    plugin: &str,
    panel: &str,
    file: &str,
) {
    mount_page(cx, kagan, window, slot, plugin, panel, file);
    run(
        cx,
        Op::Preference(PreferenceOp::Set {
            key: slot.preference().to_owned(),
            value: json!(plugin),
        }),
    )
    .unwrap();
}

fn page_held(cx: &mut TestAppContext, plugin: &str, panel: &str) -> bool {
    let slot = page_slot(plugin, panel);
    cx.update(|cx| crate::kagan::page_held(&slot, cx))
}

fn draw(cx: &mut TestAppContext, window: AnyWindowHandle) {
    cx.update_window(window, |_, window, cx| {
        crate::ui_dispatch::render_frame(window, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

fn opened(
    cx: &mut TestAppContext,
    list: &'static str,
) -> (Entity<Kagan>, AnyWindowHandle, tempfile::TempDir) {
    let (kagan, window, data) =
        open_with_plugins_then(cx, |data| install(data, "swap", SWAP, list));
    cx.simulate_window_resize(window, size(px(1400.), px(900.)));
    cx.run_until_parked();
    (kagan, window, data)
}

fn run(cx: &mut TestAppContext, op: Op) -> Result<OpResult, OpError> {
    let task = cx.update(|cx| Workspace::dispatch(op, cx));
    cx.foreground_executor().block_test(task)
}

fn choose(cx: &mut TestAppContext, slot: Slot, id: &str) {
    run(
        cx,
        Op::Plugin(PluginOp::Use {
            slot,
            id: id.parse().unwrap(),
            thread_id: None,
        }),
    )
    .unwrap();
    cx.run_until_parked();
}

fn saved(cx: &mut TestAppContext, slot: Slot) -> serde_json::Value {
    match run(
        cx,
        Op::Preference(PreferenceOp::Get {
            key: slot.preference().to_owned(),
        }),
    )
    .unwrap()
    {
        OpResult::Setting(value) => value,
        other => panic!("{other:?}"),
    }
}

fn plugin_op(cx: &mut TestAppContext, op: PluginOp) {
    run(cx, Op::Plugin(op)).unwrap();
    cx.run_until_parked();
}

fn filled(cx: &mut TestAppContext, kagan: &Entity<Kagan>, slot: Slot) -> bool {
    cx.update(|cx| replace_read::filled(kagan.read(cx), slot))
}

#[gpui_kit::test]
fn only_the_persons_choice_switches_a_slot(cx: &mut TestAppContext) {
    let (kagan, window, data) = opened(cx, LIST);
    let id = PluginId(SWAP.into());
    assert!(shows(cx, window, "project-prj_kagan"));
    assert!(!shows(cx, window, "swap-list"));
    assert_eq!(saved(cx, Slot::Threads), serde_json::Value::Null);
    let refused = run(
        cx,
        Op::Plugin(PluginOp::Use {
            slot: Slot::Threads,
            id: "dev.test.nobody".parse().unwrap(),
            thread_id: None,
        }),
    )
    .unwrap_err()
    .to_string();
    assert!(
        refused.contains("does not offer a replaceable sidebar"),
        "{refused}"
    );
    let escape = run(
        cx,
        Op::Preference(PreferenceOp::Set {
            key: Slot::Threads.preference().to_owned(),
            value: json!("../../outside"),
        }),
    )
    .unwrap_err()
    .to_string();
    assert!(escape.contains("must be a plugin id or kagan"), "{escape}");

    choose(cx, Slot::Threads, SWAP);
    wait_until(cx, |cx| shows(cx, window, "swap-list"));
    assert!(!shows(cx, window, "project-prj_kagan"));

    plugin_op(
        cx,
        PluginOp::Reload {
            id: id.clone(),
            thread_id: None,
        },
    );
    wait_until(cx, |cx| shows(cx, window, "swap-list"));
    assert_eq!(saved(cx, Slot::Threads), json!(SWAP));

    plugin_op(cx, PluginOp::Disable { id: id.clone() });
    wait_until(cx, |cx| shows(cx, window, "project-prj_kagan"));
    assert!(plugin_log(cx, SWAP).contains("The replaceable sidebar is back to built-in"));
    plugin_op(cx, PluginOp::Enable { id: id.clone() });
    cx.run_until_parked();
    assert!(!shows(cx, window, "swap-list"));
    assert!(!filled(cx, &kagan, Slot::Threads));
    assert_eq!(saved(cx, Slot::Threads), json!("kagan"));

    let other = data.path().join("other");
    std::fs::create_dir(&other).unwrap();
    std::fs::write(
        other.join("kagan.json"),
        manifest("dev.test.other").to_string(),
    )
    .unwrap();
    std::fs::write(other.join("main.js"), source(LIST)).unwrap();
    let installing = cx.update(|cx| {
        Workspace::dispatch(
            Op::Plugin(PluginOp::Install {
                source: other.display().to_string(),
                plugin: None,
                thread_id: None,
            }),
            cx,
        )
    });
    wait_until(cx, |cx| {
        cx.update(|cx| Workspace::global(cx).read(cx).approvals().count()) == 1
    });
    let approval = cx.update(|cx| {
        Workspace::global(cx)
            .read(cx)
            .approvals()
            .next()
            .expect("approval")
            .id
            .clone()
    });
    let answered = cx.update(|cx| Workspace::answer_standalone(approval, "approve".into(), cx));
    cx.foreground_executor().block_test(answered).unwrap();
    cx.foreground_executor().block_test(installing).unwrap();
    cx.run_until_parked();
    assert!(shows(cx, window, "project-prj_kagan"));
    assert!(!filled(cx, &kagan, Slot::Threads));
    assert_eq!(saved(cx, Slot::Threads), json!("kagan"));
}

#[gpui_kit::test]
fn a_sidebar_plugin_draws_only_the_list_and_the_host_keeps_questions(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = opened(cx, LIST);
    let thread = run_shell(cx);
    choose(cx, Slot::Threads, SWAP);
    wait_until(cx, |cx| shows(cx, window, "swap-row-0"));
    assert!(shows(cx, window, "fake-approval"));
    assert!(shows(cx, window, "automations-door"));
    assert!(shows(cx, window, "skills-door"));
    assert!(shows(cx, window, "plugins-door"));
    assert!(shows(cx, window, "settings-door"));
    assert!(shows(cx, window, "sidebar-new-thread"));
    assert!(!shows(cx, window, &format!("thread-{}", thread.0)));

    let asking = cx.update(|cx| {
        Workspace::dispatch(
            Op::Thread(ThreadOp::Ask {
                id: thread.clone(),
                title: "Keep going?".into(),
                options: vec![
                    InteractionOption {
                        id: "yes".into(),
                        label: "Yes".into(),
                        description: None,
                        role: None,
                    },
                    InteractionOption {
                        id: "no".into(),
                        label: "No".into(),
                        description: None,
                        role: None,
                    },
                ],
                describe: Vec::new(),
                other: false,
                fields: None,
            }),
            cx,
        )
    });
    asking.detach();
    wait_until(cx, |cx| !pending(cx, &thread).is_empty());
    let question = pending(cx, &thread).remove(0);
    let card = format!("ask-card-{}", question.id.0);
    if shows(cx, window, "needs-you-header") {
        click(cx, window, "needs-you-header");
    }
    wait_until(cx, |cx| shows(cx, window, &card));
    let list = bounds_of(cx, window, "replaced-threads");
    let real = bounds_of(cx, window, &card);
    assert!(
        !list.intersects(&real),
        "the host's question {real:?} sits inside the plugin's list {list:?}"
    );
    assert!(list.intersects(&bounds_of(cx, window, "fake-approval")));
    click(cx, window, &format!("ask-option-{}-yes", question.id.0));
    cx.run_until_parked();
    click(cx, window, &format!("ask-submit-{}", question.id.0));
    wait_until(cx, |cx| pending(cx, &thread).is_empty());
}

#[gpui_kit::test]
fn a_sidebar_that_throws_gives_the_built_in_back_and_says_why(cx: &mut TestAppContext) {
    let (kagan, window, _data) = opened(cx, THROWS);
    choose(cx, Slot::Threads, SWAP);
    wait_until(cx, |cx| saved(cx, Slot::Threads) == json!("kagan"));
    assert!(shows(cx, window, "project-prj_kagan"));
    assert!(!filled(cx, &kagan, Slot::Threads));
    let log = plugin_log(cx, SWAP);
    assert!(
        log.contains("The replaceable sidebar is back to built-in: its view threw"),
        "{log}"
    );
    assert!(log.contains("list exploded"), "{log}");
}

#[gpui_kit::test]
fn the_built_in_key_works_while_the_plugin_holds_focus(cx: &mut TestAppContext) {
    let (kagan, window, _data) = opened(cx, GRABS);
    choose(cx, Slot::Threads, SWAP);
    wait_until(cx, |cx| shows(cx, window, "swap-list"));
    wait_until(cx, |cx| {
        cx.update_window(window, |_, window, cx| {
            replace_read::holds_focus(kagan.read(cx), Slot::Threads, window, cx)
        })
        .unwrap()
    });
    cx.simulate_keystrokes(window, &chord("UseBuiltInSidebar"));
    wait_until(cx, |cx| shows(cx, window, "project-prj_kagan"));
    assert!(!filled(cx, &kagan, Slot::Threads));
    assert!(
        cx.update_window(window, |_, window, cx| {
            replace_read::window_holds_keys(kagan.read(cx), window, cx)
        })
        .unwrap()
    );
    assert_eq!(saved(cx, Slot::Threads), json!("kagan"));
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_review_plugin_adds_notes_that_only_the_host_sends(cx: &mut TestAppContext) {
    let (kagan, window, data) = opened(cx, LIST);
    let (_thread, _repo) = repo_thread(cx, window, data.path());
    choose(cx, Slot::Review, SWAP);
    wait_until(cx, |cx| shows(cx, window, "change-notes.txt"));
    click(cx, window, "change-notes.txt");
    wait_until(cx, |cx| label(cx, window, "swap-diff-files") == "notes.txt");
    assert_eq!(label(cx, window, "swap-diff-path"), "notes.txt");
    assert!(!shows(cx, window, "comment-New-2"));
    assert!(shows(cx, window, "review-discard"));
    click(cx, window, "swap-comment");
    wait_until(cx, |cx| {
        cx.update(|cx| review_read::review_note_count(kagan.read(cx))) == 1
    });
    click(cx, window, "review-send");
    wait_until(cx, |cx| !shows(cx, window, "review"));
    wait_until(cx, |cx| {
        crate::tests::kagan::grid_text(cx, &kagan).contains("from the plugin")
    });
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_review_opened_again_tells_a_reloaded_plugin_its_file(cx: &mut TestAppContext) {
    let (_kagan, window, data) = opened(cx, LIST);
    let (thread, _repo) = repo_thread(cx, window, data.path());
    let other = run_shell(cx);
    choose(cx, Slot::Review, SWAP);
    wait_until(cx, |cx| shows(cx, window, "change-notes.txt"));
    click(cx, window, "change-notes.txt");
    wait_until(cx, |cx| label(cx, window, "swap-diff-path") == "notes.txt");
    click(cx, window, &format!("thread-{}", other.0));
    wait_until(cx, |cx| !shows(cx, window, "review"));
    plugin_op(
        cx,
        PluginOp::Reload {
            id: PluginId(SWAP.into()),
            thread_id: None,
        },
    );
    click(cx, window, &format!("thread-{}", thread.0));
    wait_until(cx, |cx| shows(cx, window, "change-notes.txt"));
    click(cx, window, "change-notes.txt");
    wait_until(cx, |cx| label(cx, window, "swap-diff-path") == "notes.txt");
}

#[cfg(unix)]
#[gpui_kit::test]
fn settings_picks_the_review_and_the_key_takes_it_back(cx: &mut TestAppContext) {
    let (kagan, window, data) = opened(cx, LIST);
    let _ = repo_thread(cx, window, data.path());
    open_settings(cx, window);
    click(cx, window, "settings-section-installed");
    wait_until(cx, |cx| shows(cx, window, "settings-page"));
    let note = label(cx, window, &format!("setting-row-{SWAP}-note"));
    assert!(
        note.contains("offers a replaceable sidebar")
            && note.contains("offers a replaceable review"),
        "{note}"
    );
    assert_eq!(label(cx, window, "slot-review"), "Built-in");
    let choice = format!("slot-review-{SWAP}");
    assert!(
        !shows(cx, window, &choice),
        "the choices stay in the menu until it opens"
    );
    click(cx, window, "slot-review");
    wait_until(cx, |cx| shows(cx, window, &choice));
    click(cx, window, &choice);
    wait_until(cx, |cx| saved(cx, Slot::Review) == json!(SWAP));
    wait_until(cx, |cx| label(cx, window, "slot-review") == "Swap");
    wait_until(cx, |cx| filled(cx, &kagan, Slot::Review));
    crate::tests::kagan::press_key(cx, window, "escape");
    wait_until(cx, |cx| shows(cx, window, "change-notes.txt"));
    click(cx, window, "change-notes.txt");
    wait_until(cx, |cx| label(cx, window, "swap-diff-path") == "notes.txt");
    click(cx, window, "swap-comment");
    cx.simulate_keystrokes(window, &chord("UseBuiltInReview"));
    wait_until(cx, |cx| shows(cx, window, "comment-New-2"));
    assert!(!shows(cx, window, "swap-diff-path"));
    assert_eq!(saved(cx, Slot::Review), json!("kagan"));
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_plugin_reads_changes_only_of_listed_threads(cx: &mut TestAppContext) {
    let (_kagan, window, data) = opened(cx, LIST);
    let (thread, repo) = repo_thread(cx, window, data.path());
    // git runs outside the test clock, so the answer is polled rather than blocked on.
    let probe = |cx: &mut TestAppContext, thread: &ThreadId| {
        let answer = std::rc::Rc::new(std::cell::RefCell::new(None));
        let slot = answer.clone();
        let op = Op::Plugin(PluginOp::Cli {
            name: "swap".into(),
            command: "changes".into(),
            argv: vec![thread.0.clone()],
            cwd: repo.clone(),
            thread_id: None,
            project_id: None,
        });
        cx.update(|cx| {
            let task = Workspace::dispatch(op, cx);
            cx.spawn(async move |_| *slot.borrow_mut() = Some(task.await))
                .detach();
        });
        wait_until(cx, |_| answer.borrow().is_some());
        answer.take().unwrap().unwrap()
    };
    let OpResult::Cli { stdout, .. } = probe(cx, &thread) else {
        panic!("cli");
    };
    assert_eq!(stdout, "notes.txt");
    run(cx, Op::Thread(ThreadOp::Archive { id: thread.clone() })).unwrap();
    cx.run_until_parked();
    let OpResult::Cli { stderr, .. } = probe(cx, &thread) else {
        panic!("cli");
    };
    assert!(stderr.contains("is not in kagan's thread list"), "{stderr}");
}

#[cfg(unix)]
fn copy_ui(from: &Path, to: &Path) {
    if !from.is_dir() {
        return;
    }
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        std::fs::copy(entry.path(), to.join(entry.file_name())).unwrap();
    }
}

#[cfg(unix)]
fn install_example(data: &Path, name: &str) {
    let from = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/plugins")
        .join(name);
    let root = data.join(name);
    std::fs::create_dir(&root).unwrap();
    for file in ["kagan.json", "main.js", "icon.svg"] {
        std::fs::copy(from.join(file), root.join(file)).unwrap();
    }
    copy_ui(&from.join("ui"), &root.join("ui"));
    let manifest: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(root.join("kagan.json")).unwrap()).unwrap();
    let store = kg_store::Store::open(data.join("kagan.sqlite3")).unwrap();
    store
        .insert_plugin(&Plugin {
            id: PluginId(manifest["id"].as_str().unwrap().into()),
            source: root.display().to_string(),
            root,
            commit: None,
            enabled: true,
            approved: json!({"powers": {"areas": ["threads"]}, "downloads": {}, "folders": {}}),
            skills: Vec::new(),
            error: None,
        })
        .unwrap();
}

#[cfg(unix)]
#[gpui_kit::test]
fn the_bundled_examples_fill_both_slots(cx: &mut TestAppContext) {
    let (kagan, window, data) = open_with_plugins_then(cx, |data| {
        install_example(data, "sidebar");
        install_example(data, "review");
    });
    cx.simulate_window_resize(window, size(px(1400.), px(900.)));
    cx.run_until_parked();
    let (thread, _repo) = repo_thread(cx, window, data.path());
    choose(cx, Slot::Review, "dev.kagan.plain-diff");
    wait_until(cx, |cx| shows(cx, window, "change-notes.txt"));
    click(cx, window, "change-notes.txt");
    wait_until(cx, |cx| label(cx, window, "plain-diff-2") == "+two");
    click(cx, window, "plain-diff-2");
    wait_until(cx, |cx| {
        cx.update(|cx| review_read::review_note_count(kagan.read(cx))) == 1
    });
    let other = run_shell(cx);
    click(cx, window, &format!("thread-{}", other.0));
    wait_until(cx, |cx| {
        cx.update(|cx| kagan.read(cx).shown_thread(cx)) == Some(other.clone())
    });
    preload(cx, "dev.kagan.plain-list");
    choose_page(
        cx,
        &kagan,
        window,
        Slot::Threads,
        "dev.kagan.plain-list",
        "list",
        "ui/index.html",
    );
    draw(cx, window);
    let frame = web_frame("dev.kagan.plain-list", "list");
    wait_until(cx, |cx| shows(cx, window, &frame));
    assert!(filled(cx, &kagan, Slot::Threads));
    assert!(page_held(cx, "dev.kagan.plain-list", "list"));
    assert!(shows(cx, window, "sidebar-new-thread"));
    let plugin = PluginId("dev.kagan.plain-list".into());
    let open = json!({"type": "open", "threadId": thread.0}).to_string();
    assert!(cx.update(|cx| crate::kagan::inject(&plugin, "list", &open, cx)));
    wait_until(cx, |cx| {
        cx.update(|cx| kagan.read(cx).shown_thread(cx)) == Some(thread.clone())
    });
}

#[cfg(unix)]
fn opened_with(
    cx: &mut TestAppContext,
    entry: String,
) -> (Entity<Kagan>, AnyWindowHandle, tempfile::TempDir) {
    let (kagan, window, data) =
        open_with_plugins_then(cx, move |data| install_with(data, "swap", SWAP, &entry));
    cx.simulate_window_resize(window, size(px(1400.), px(900.)));
    cx.run_until_parked();
    (kagan, window, data)
}

fn back_to_built_in(cx: &mut TestAppContext, slot: Slot, because: &str) {
    back_to_built_in_of(cx, slot, SWAP, because);
}

fn back_to_built_in_of(cx: &mut TestAppContext, slot: Slot, plugin: &str, because: &str) {
    wait_until(cx, |cx| saved(cx, slot) == json!("kagan"));
    let log = plugin_log(cx, plugin);
    assert!(
        log.contains(&format!("The {} is back to built-in", slot.name())) && log.contains(because),
        "{log}"
    );
}

fn ask(cx: &mut TestAppContext, thread: &ThreadId) -> kg_domain::PendingInteraction {
    let asking = cx.update(|cx| {
        Workspace::dispatch(
            Op::Thread(ThreadOp::Ask {
                id: thread.clone(),
                title: "Keep going?".into(),
                options: vec![
                    InteractionOption {
                        id: "yes".into(),
                        label: "Yes".into(),
                        description: None,
                        role: None,
                    },
                    InteractionOption {
                        id: "no".into(),
                        label: "No".into(),
                        description: None,
                        role: None,
                    },
                ],
                describe: Vec::new(),
                other: false,
                fields: None,
            }),
            cx,
        )
    });
    asking.detach();
    wait_until(cx, |cx| !pending(cx, thread).is_empty());
    pending(cx, thread).remove(0)
}

pub(super) fn answer_standalone(cx: &mut TestAppContext, option: &str) {
    wait_until(cx, |cx| {
        cx.update(|cx| Workspace::global(cx).read(cx).approvals().count()) == 1
    });
    let approval = cx.update(|cx| {
        Workspace::global(cx)
            .read(cx)
            .approvals()
            .next()
            .expect("approval")
            .id
            .clone()
    });
    let answered = cx.update(|cx| Workspace::answer_standalone(approval, option.into(), cx));
    cx.foreground_executor().block_test(answered).unwrap();
}

#[gpui_kit::test]
fn a_replacement_that_floats_goes_back(cx: &mut TestAppContext) {
    let (kagan, window, _data) = opened(cx, POPS);
    choose(cx, Slot::Threads, SWAP);
    back_to_built_in(cx, Slot::Threads, "uses Popover");
    assert!(shows(cx, window, "project-prj_kagan"));
    assert!(!shows(cx, window, "fake-approval"));
    assert!(!filled(cx, &kagan, Slot::Threads));
}

#[gpui_kit::test]
fn a_replacement_with_a_tooltip_goes_back(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = opened(cx, TIPS);
    choose(cx, Slot::Threads, SWAP);
    back_to_built_in(cx, Slot::Threads, "uses Tooltip");
    assert!(shows(cx, window, "project-prj_kagan"));
}

#[gpui_kit::test]
fn a_cover_cannot_take_clicks_outside_its_frame(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = opened(cx, COVERS);
    let thread = run_shell(cx);
    choose(cx, Slot::Threads, SWAP);
    wait_until(cx, |cx| shows(cx, window, "swap-list"));
    let question = ask(cx, &thread);
    if shows(cx, window, "needs-you-header") {
        click(cx, window, "needs-you-header");
    }
    wait_until(cx, |cx| {
        shows(cx, window, &format!("ask-card-{}", question.id.0))
    });
    click(cx, window, &format!("ask-option-{}-yes", question.id.0));
    cx.run_until_parked();
    click(cx, window, &format!("ask-submit-{}", question.id.0));
    wait_until(cx, |cx| pending(cx, &thread).is_empty());
    assert_eq!(label(cx, window, "swap-list"), "Swap list 0");
}

#[gpui_kit::test]
fn a_view_that_never_finishes_drawing_goes_back(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = opened(cx, LOOPS);
    choose(cx, Slot::Threads, SWAP);
    back_to_built_in(cx, Slot::Threads, "its view threw");
    assert!(shows(cx, window, "project-prj_kagan"));
}

#[gpui_kit::test]
fn a_plugin_that_stops_offering_or_starting_gives_the_built_in_back(cx: &mut TestAppContext) {
    let (_kagan, window, data) = opened(cx, LIST);
    let id = PluginId(SWAP.into());
    let reload = |cx: &mut TestAppContext| {
        let _ = run(
            cx,
            Op::Plugin(PluginOp::Reload {
                id: id.clone(),
                thread_id: None,
            }),
        );
        cx.run_until_parked();
    };

    choose(cx, Slot::Threads, SWAP);
    wait_until(cx, |cx| shows(cx, window, "swap-list"));
    let mut dropped = manifest(SWAP);
    dropped["ui"]["panels"][0]
        .as_object_mut()
        .unwrap()
        .remove("replaces");
    std::fs::write(data.path().join("swap/kagan.json"), dropped.to_string()).unwrap();
    reload(cx);
    back_to_built_in(cx, Slot::Threads, "no longer offers it");

    std::fs::write(
        data.path().join("swap/kagan.json"),
        manifest(SWAP).to_string(),
    )
    .unwrap();
    reload(cx);
    choose(cx, Slot::Threads, SWAP);
    wait_until(cx, |cx| shows(cx, window, "swap-list"));
    std::fs::write(data.path().join("swap/main.js"), "export default (").unwrap();
    reload(cx);
    wait_until(cx, |cx| saved(cx, Slot::Threads) == json!("kagan"));
    assert!(shows(cx, window, "project-prj_kagan"));
}

#[gpui_kit::test]
fn removing_the_plugin_gives_the_built_in_back(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = opened(cx, LIST);
    choose(cx, Slot::Threads, SWAP);
    wait_until(cx, |cx| shows(cx, window, "swap-list"));
    let removing = cx.update(|cx| {
        Workspace::dispatch(
            Op::Plugin(PluginOp::Remove {
                id: PluginId(SWAP.into()),
                thread_id: None,
            }),
            cx,
        )
    });
    answer_standalone(cx, "approve");
    cx.foreground_executor().block_test(removing).unwrap();
    wait_until(cx, |cx| shows(cx, window, "project-prj_kagan"));
    assert_eq!(saved(cx, Slot::Threads), json!("kagan"));
}

#[gpui_kit::test]
fn a_request_from_outside_the_window_asks_the_person(cx: &mut TestAppContext) {
    let (kagan, window, _data) = opened(cx, LIST);
    let (_keep, gone) = async_channel::bounded::<()>(1);
    let from_terminal = |cx: &mut TestAppContext, op: Op| {
        let gone = gone.clone();
        cx.update(|cx| Workspace::dispatch_for(op, Some(kg_core::Requester::new(gone)), cx))
    };
    let set = from_terminal(
        cx,
        Op::Preference(PreferenceOp::Set {
            key: Slot::Threads.preference().to_owned(),
            value: json!(SWAP),
        }),
    );
    let refused = cx
        .foreground_executor()
        .block_test(set)
        .unwrap_err()
        .to_string();
    assert!(
        refused.contains("kg plugin use, which asks a person"),
        "{refused}"
    );

    let choosing = Op::Plugin(PluginOp::Use {
        slot: Slot::Threads,
        id: SWAP.parse().unwrap(),
        thread_id: None,
    });
    let declined = from_terminal(cx, choosing.clone());
    answer_standalone(cx, "decline");
    assert!(cx.foreground_executor().block_test(declined).is_err());
    cx.run_until_parked();
    assert!(!filled(cx, &kagan, Slot::Threads));
    assert_eq!(saved(cx, Slot::Threads), serde_json::Value::Null);

    let approved = from_terminal(cx, choosing);
    answer_standalone(cx, "approve");
    cx.foreground_executor().block_test(approved).unwrap();
    wait_until(cx, |cx| shows(cx, window, "swap-list"));
}

#[cfg(unix)]
#[gpui_kit::test]
fn the_review_key_works_while_the_review_plugin_holds_focus(cx: &mut TestAppContext) {
    let (kagan, window, data) = opened_with(cx, source_with(LIST, DIFF_GRABS));
    let _ = repo_thread(cx, window, data.path());
    choose(cx, Slot::Review, SWAP);
    wait_until(cx, |cx| shows(cx, window, "change-notes.txt"));
    click(cx, window, "change-notes.txt");
    wait_until(cx, |cx| label(cx, window, "swap-diff-path") == "notes.txt");
    wait_until(cx, |cx| {
        cx.update_window(window, |_, window, cx| {
            replace_read::holds_focus(kagan.read(cx), Slot::Review, window, cx)
        })
        .unwrap()
    });
    cx.simulate_keystrokes(window, &chord("UseBuiltInReview"));
    wait_until(cx, |cx| shows(cx, window, "comment-New-2"));
    assert_eq!(saved(cx, Slot::Review), json!("kagan"));
    assert!(
        cx.update_window(window, |_, window, cx| {
            replace_read::window_holds_keys(kagan.read(cx), window, cx)
        })
        .unwrap()
    );
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_comment_must_name_a_changed_file_and_stay_short(cx: &mut TestAppContext) {
    let (kagan, window, data) = opened(cx, LIST);
    let _ = repo_thread(cx, window, data.path());
    choose(cx, Slot::Review, SWAP);
    wait_until(cx, |cx| shows(cx, window, "change-notes.txt"));
    click(cx, window, "change-notes.txt");
    wait_until(cx, |cx| label(cx, window, "swap-diff-path") == "notes.txt");
    click(cx, window, "swap-comment-elsewhere");
    wait_until(cx, |cx| label(cx, window, "swap-said") != "none");
    assert!(
        label(cx, window, "swap-said").contains("nope.txt is not a changed file"),
        "{}",
        label(cx, window, "swap-said")
    );
    click(cx, window, "swap-comment-long");
    wait_until(cx, |cx| {
        label(cx, window, "swap-said").contains("at most 4096")
    });
    assert_eq!(
        cx.update(|cx| review_read::review_note_count(kagan.read(cx))),
        0
    );
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_comment_goes_to_the_front_window_once(cx: &mut TestAppContext) {
    let (_first, first, data) = opened(cx, LIST);
    let (thread, _repo) = crate::tests::kagan::repo_thread(cx, first, data.path());
    let task = cx.update(crate::kagan::open);
    let second = cx.foreground_executor().block_test(task).unwrap();
    cx.run_until_parked();
    let window = cx.update(|cx| cx.windows()[1]);
    cx.simulate_window_resize(window, size(px(1400.), px(900.)));
    let _ = cx.update_window(window, |_, window, _| window.activate_window());
    click(cx, window, &format!("thread-{}", thread.0));
    show_panels(cx, window);
    wait_until(cx, |cx| {
        cx.update(|cx| {
            kg_plugins::HostUi::global(cx)
                .unwrap()
                .read(cx)
                .targets(window.window_id())
        })
    });
    choose(cx, Slot::Review, SWAP);
    wait_until(cx, |cx| shows(cx, window, "change-notes.txt"));
    click(cx, window, "change-notes.txt");
    wait_until(cx, |cx| label(cx, window, "swap-diff-path") == "notes.txt");
    click(cx, window, "swap-comment");
    wait_until(cx, |cx| label(cx, window, "swap-said") != "none");
    assert_eq!(label(cx, window, "swap-said"), "ok");
    assert_eq!(
        cx.update(|cx| review_read::review_note_count(second.read(cx))),
        1
    );
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_plugin_cannot_read_a_hidden_thread(cx: &mut TestAppContext) {
    let (_kagan, _window, data) = opened(cx, LIST);
    let hidden = crate::tests::kagan::run_hidden_shell(cx);
    let answer = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot = answer.clone();
    let op = Op::Plugin(PluginOp::Cli {
        name: "swap".into(),
        command: "changes".into(),
        argv: vec![hidden.0.clone()],
        cwd: data.path().to_path_buf(),
        thread_id: None,
        project_id: None,
    });
    cx.update(|cx| {
        let task = Workspace::dispatch(op, cx);
        cx.spawn(async move |_| *slot.borrow_mut() = Some(task.await))
            .detach();
    });
    wait_until(cx, |_| answer.borrow().is_some());
    let Some(Ok(OpResult::Cli { stderr, .. })) = answer.take() else {
        panic!("cli");
    };
    assert!(stderr.contains("is not in kagan's thread list"), "{stderr}");
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_review_cover_cannot_take_the_hosts_clicks(cx: &mut TestAppContext) {
    let (_kagan, window, data) = opened_with(cx, source_with(LIST, DIFF_COVERS));
    let _ = repo_thread(cx, window, data.path());
    choose(cx, Slot::Review, SWAP);
    wait_until(cx, |cx| shows(cx, window, "change-notes.txt"));
    click(cx, window, "change-notes.txt");
    wait_until(cx, |cx| label(cx, window, "swap-diff-path") == "notes.txt");
    open_settings(cx, window);
    wait_until(cx, |cx| shows(cx, window, "settings-page"));
}

#[gpui_kit::test]
fn a_slot_button_clicked_by_kg_ui_needs_a_person(cx: &mut TestAppContext) {
    let (kagan, window, _data) = opened(cx, LIST);
    open_settings(cx, window);
    click(cx, window, "settings-section-installed");
    wait_until(cx, |cx| present(cx, window, "slot-threads"));
    click(cx, window, "slot-threads");
    let choice = format!("slot-threads-{SWAP}");
    wait_until(cx, |cx| shows(cx, window, &choice));
    let clicked = run(
        cx,
        Op::Ui(kg_domain::UiOp::Click {
            element_id: choice,
            within: None,
            window: 0,
        }),
    );
    assert!(
        matches!(clicked, Err(OpError::Invalid(ref message)) if message == kg_domain::UI_PERSON_ONLY),
        "{clicked:?}"
    );
    cx.run_until_parked();
    assert_eq!(saved(cx, Slot::Threads), serde_json::Value::Null);
    assert!(!filled(cx, &kagan, Slot::Threads));
}

#[gpui_kit::test]
fn a_popup_or_a_dialog_in_a_replacement_goes_back(cx: &mut TestAppContext) {
    for (body, name) in [(POPUP, "uses Popup"), (DIALOG, "uses Dialog")] {
        let (_kagan, window, _data) = opened(cx, body);
        choose(cx, Slot::Threads, SWAP);
        back_to_built_in(cx, Slot::Threads, name);
        assert!(shows(cx, window, "project-prj_kagan"));
        cx.update(|cx| {
            for handle in cx.windows() {
                let _ = handle.update(cx, |_, window, _| window.remove_window());
            }
        });
        cx.run_until_parked();
    }
}

#[gpui_kit::test]
fn a_popover_opened_later_still_goes_back(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = opened(cx, LATE);
    choose(cx, Slot::Threads, SWAP);
    wait_until(cx, |cx| shows(cx, window, "swap-list"));
    assert_eq!(saved(cx, Slot::Threads), json!(SWAP));
    back_to_built_in(cx, Slot::Threads, "uses Popover");
    assert!(shows(cx, window, "project-prj_kagan"));
}

#[gpui_kit::test]
fn a_web_sidebar_takes_the_use_built_in_chord_from_its_page(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open_with_plugins_then(cx, |data| install_web(data, WEB, None));
    cx.simulate_window_resize(window, size(px(1400.), px(900.)));
    cx.run_until_parked();
    preload(cx, WEB);
    choose_page(
        cx,
        &kagan,
        window,
        Slot::Threads,
        WEB,
        "list",
        "ui/list.html",
    );
    draw(cx, window);
    wait_until(cx, |cx| shows(cx, window, &web_frame(WEB, "list")));
    let page = crate::kagan::web_panel::fake_page(WEB, "list");
    for key in chord("UseBuiltInSidebar").split_whitespace() {
        let handled = cx
            .update_window(window, |_, window, cx| page.press(key, window, cx))
            .unwrap();
        assert!(handled, "{key} was left to the page");
    }
    wait_until(cx, |cx| shows(cx, window, "project-prj_kagan"));
    assert!(!filled(cx, &kagan, Slot::Threads));
    assert_eq!(saved(cx, Slot::Threads), json!("kagan"));
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_web_review_page_keeps_review_scoped_chords(cx: &mut TestAppContext) {
    let (kagan, window, data) = open_with_plugins_then(cx, |data| install_web(data, WEB, None));
    cx.simulate_window_resize(window, size(px(1400.), px(900.)));
    cx.run_until_parked();
    preload(cx, WEB);
    let (_thread, _repo) = repo_thread(cx, window, data.path());
    choose_page(
        cx,
        &kagan,
        window,
        Slot::Review,
        WEB,
        "diff",
        "ui/diff.html",
    );
    click(cx, window, "change-notes.txt");
    draw(cx, window);
    let frame = web_frame(WEB, "diff");
    wait_until(cx, |cx| shows(cx, window, &frame));
    let page = crate::kagan::web_panel::fake_page(WEB, "diff");
    for action in ["FindInDiff", "NextMatch", "PrevMatch"] {
        let key = chord(action);
        let handled = cx
            .update_window(window, |_, window, cx| page.press(&key, window, cx))
            .unwrap();
        assert!(!handled, "{action} ({key}) was taken from the review page");
    }
    let before = kagan.read_with(cx, |kagan, _| kagan.left_open());
    let window_chord = chord("ToggleSidebar");
    let handled = cx
        .update_window(window, |_, window, cx| {
            page.press(&window_chord, window, cx)
        })
        .unwrap();
    cx.run_until_parked();
    assert!(handled, "{window_chord} was left to the page");
    assert_ne!(
        kagan.read_with(cx, |kagan, _| kagan.left_open()),
        before,
        "the window chord did not run"
    );
}

#[gpui_kit::test]
fn a_web_sidebar_fills_the_slot_and_keeps_the_hosts_chrome(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open_with_plugins_then(cx, |data| install_web(data, WEB, None));
    cx.simulate_window_resize(window, size(px(1400.), px(900.)));
    cx.run_until_parked();
    preload(cx, WEB);
    let thread = run_shell(cx);
    choose_page(
        cx,
        &kagan,
        window,
        Slot::Threads,
        WEB,
        "list",
        "ui/list.html",
    );
    draw(cx, window);
    let frame = web_frame(WEB, "list");
    wait_until(cx, |cx| shows(cx, window, &frame));
    assert_eq!(label(cx, window, &frame), "Web list");
    assert!(filled(cx, &kagan, Slot::Threads));
    assert!(page_held(cx, WEB, "list"));
    assert!(!shows(cx, window, "project-prj_kagan"));
    assert!(!shows(cx, window, &format!("thread-{}", thread.0)));
    assert!(shows(cx, window, "sidebar-new-thread"));
    assert!(shows(cx, window, "automations-door"));
    draw(cx, window);
    assert!(shows(cx, window, &frame));
    assert!(filled(cx, &kagan, Slot::Threads));
    assert!(page_held(cx, WEB, "list"));

    let question = ask(cx, &thread);
    if shows(cx, window, "needs-you-header") {
        click(cx, window, "needs-you-header");
    }
    let card = format!("ask-card-{}", question.id.0);
    wait_until(cx, |cx| shows(cx, window, &card));
    let list = bounds_of(cx, window, "replaced-threads");
    let real = bounds_of(cx, window, &card);
    assert!(
        !list.intersects(&real),
        "the question {real:?} sits in {list:?}"
    );

    cx.simulate_keystrokes(window, &chord("UseBuiltInSidebar"));
    wait_until(cx, |cx| shows(cx, window, "project-prj_kagan"));
    assert!(!filled(cx, &kagan, Slot::Threads));
    assert_eq!(saved(cx, Slot::Threads), json!("kagan"));
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_web_review_fills_the_slot_keeps_the_host_footer_and_receives_props(cx: &mut TestAppContext) {
    let proof = std::rc::Rc::new(std::cell::RefCell::new(PathBuf::new()));
    let written = proof.clone();
    let (kagan, window, data) = open_with_plugins_then(cx, move |data| {
        let path = data
            .join("plugins")
            .join(WEB)
            .join("data")
            .join("proof.json");
        *written.borrow_mut() = path.clone();
        install_web(data, WEB, Some(&path));
    });
    cx.simulate_window_resize(window, size(px(1400.), px(900.)));
    cx.run_until_parked();
    preload(cx, WEB);
    let (_thread, _repo) = repo_thread(cx, window, data.path());
    choose_page(
        cx,
        &kagan,
        window,
        Slot::Review,
        WEB,
        "diff",
        "ui/diff.html",
    );
    click(cx, window, "change-notes.txt");
    draw(cx, window);
    let frame = web_frame(WEB, "diff");
    wait_until(cx, |cx| shows(cx, window, &frame));
    assert_eq!(label(cx, window, &frame), "Web diff");
    assert!(filled(cx, &kagan, Slot::Review));
    assert!(page_held(cx, WEB, "diff"));
    assert!(shows(cx, window, "review-discard"));
    assert!(!shows(cx, window, "comment-New-2"));
    let frame_box = bounds_of(cx, window, &frame);
    assert!(
        frame_box.size.height.as_f32() > 100.,
        "the review frame has no height: {frame_box:?}"
    );
    let footer = bounds_of(cx, window, "review-discard");
    assert!(
        footer.origin.y.as_f32()
            >= frame_box.origin.y.as_f32() + frame_box.size.height.as_f32() - 1.,
        "the review footer {footer:?} is not below the frame {frame_box:?}"
    );
    draw(cx, window);
    assert!(shows(cx, window, &frame));
    assert!(filled(cx, &kagan, Slot::Review));
    assert!(page_held(cx, WEB, "diff"));
    wait_until(cx, |_| {
        let text = std::fs::read_to_string(proof.borrow().as_path()).unwrap_or_default();
        text.contains("notes.txt")
    });
    let text = std::fs::read_to_string(proof.borrow().as_path()).unwrap_or_default();
    assert!(text.contains("notes.txt"), "{text}");

    cx.simulate_keystrokes(window, &chord("UseBuiltInReview"));
    wait_until(cx, |cx| shows(cx, window, "comment-New-2"));
    assert!(!filled(cx, &kagan, Slot::Review));
    assert_eq!(saved(cx, Slot::Review), json!("kagan"));
}

#[gpui_kit::test]
fn a_web_chat_fills_only_while_a_chat_is_on_screen_and_keeps_the_prompt(cx: &mut TestAppContext) {
    use super::chat::{CHAT, SHELL, seed};
    let (kagan, window, _data) = open_with_plugins_then(cx, |data| {
        seed(data);
        install_web(data, WEB, None);
    });
    cx.simulate_window_resize(window, size(px(1400.), px(900.)));
    cx.run_until_parked();
    preload(cx, WEB);
    click(cx, window, &format!("thread-{CHAT}"));
    choose_page(cx, &kagan, window, Slot::Chat, WEB, "chat", "ui/chat.html");
    draw(cx, window);
    let frame = web_frame(WEB, "chat");
    wait_until(cx, |cx| shows(cx, window, &frame));
    assert!(filled(cx, &kagan, Slot::Chat));
    assert!(page_held(cx, WEB, "chat"));
    assert!(shows(cx, window, "chat-prompt"));
    assert!(!shows(cx, window, "chat-transcript"));
    let frame_box = bounds_of(cx, window, &frame);
    assert!(
        frame_box.size.height.as_f32() > 100.,
        "the chat frame has no height: {frame_box:?}"
    );
    let prompt = bounds_of(cx, window, "chat-prompt");
    assert!(
        prompt.origin.y.as_f32()
            >= frame_box.origin.y.as_f32() + frame_box.size.height.as_f32() - 1.,
        "the chat prompt {prompt:?} is not below the frame {frame_box:?}"
    );
    draw(cx, window);
    assert!(shows(cx, window, &frame));
    assert!(filled(cx, &kagan, Slot::Chat));
    assert!(page_held(cx, WEB, "chat"));

    click(cx, window, &format!("thread-{SHELL}"));
    wait_until(cx, |cx| !shows(cx, window, &frame));
    assert!(!filled(cx, &kagan, Slot::Chat));
    assert!(!page_held(cx, WEB, "chat"));

    let id = PluginId(WEB.into());
    let key = page_slot(WEB, "chat");
    cx.update_window(window, |_, window, cx| {
        kagan.update(cx, |kagan, cx| {
            kagan.select(ThreadId(CHAT.into()), window, cx);
        });
        crate::kagan::testing_page(&id, "chat", "ui/chat.html", &key, true, cx);
        kagan.update(cx, |_, cx| cx.notify());
    })
    .unwrap();
    draw(cx, window);
    wait_until(cx, |cx| shows(cx, window, &frame));
    assert!(filled(cx, &kagan, Slot::Chat));
    assert!(page_held(cx, WEB, "chat"));
    cx.simulate_keystrokes(window, &chord("UseBuiltInChat"));
    wait_until(cx, |cx| shows(cx, window, "chat-transcript"));
    assert!(!filled(cx, &kagan, Slot::Chat));
    assert_eq!(saved(cx, Slot::Chat), json!("kagan"));
}

#[gpui_kit::test]
fn a_web_replacement_whose_page_fails_to_load_gives_the_built_in_back(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open_with_plugins_then(cx, |data| install_web(data, WEB, None));
    cx.simulate_window_resize(window, size(px(1400.), px(900.)));
    cx.run_until_parked();
    choose(cx, Slot::Threads, WEB);
    back_to_built_in_of(cx, Slot::Threads, WEB, "its page did not load");
    assert!(shows(cx, window, "project-prj_kagan"));
    assert!(!filled(cx, &kagan, Slot::Threads));
    assert!(!shows(cx, window, &web_frame(WEB, "list")));
}

#[gpui_kit::test]
fn a_web_replacement_whose_page_cannot_be_served_gives_the_built_in_back(cx: &mut TestAppContext) {
    let (kagan, window, data) = open_with_plugins_then(cx, |data| install_web(data, WEB, None));
    cx.simulate_window_resize(window, size(px(1400.), px(900.)));
    cx.run_until_parked();
    preload(cx, WEB);
    choose_page(
        cx,
        &kagan,
        window,
        Slot::Threads,
        WEB,
        "list",
        "ui/list.html",
    );
    draw(cx, window);
    wait_until(cx, |cx| shows(cx, window, &web_frame(WEB, "list")));
    assert!(filled(cx, &kagan, Slot::Threads));
    assert!(page_held(cx, WEB, "list"));
    std::fs::remove_file(data.path().join("web-swap").join("ui").join("list.html")).unwrap();
    let plugin = PluginId(WEB.into());
    assert!(cx.update(|cx| crate::kagan::serve_page(&plugin, "list", cx)));
    draw(cx, window);
    back_to_built_in_of(cx, Slot::Threads, WEB, "its page did not load");
    let log = plugin_log(cx, WEB);
    assert!(log.contains("the page could not be served (404)"), "{log}");
    assert!(shows(cx, window, "project-prj_kagan"));
    assert!(!filled(cx, &kagan, Slot::Threads));
    assert!(!page_held(cx, WEB, "list"));
    assert!(!shows(cx, window, &web_frame(WEB, "list")));
}

#[gpui_kit::test]
fn a_web_page_that_stops_gives_the_built_in_back(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open_with_plugins_then(cx, |data| install_web(data, WEB, None));
    cx.simulate_window_resize(window, size(px(1400.), px(900.)));
    cx.run_until_parked();
    preload(cx, WEB);
    choose_page(
        cx,
        &kagan,
        window,
        Slot::Threads,
        WEB,
        "list",
        "ui/list.html",
    );
    draw(cx, window);
    let frame = web_frame(WEB, "list");
    wait_until(cx, |cx| shows(cx, window, &frame));
    assert!(filled(cx, &kagan, Slot::Threads));
    assert!(page_held(cx, WEB, "list"));
    let plugin = PluginId(WEB.into());
    assert!(cx.update(|cx| crate::kagan::page_failed(&plugin, "list", cx)));
    draw(cx, window);
    back_to_built_in_of(
        cx,
        Slot::Threads,
        WEB,
        "its page did not load: the page stopped",
    );
    let log = plugin_log(cx, WEB);
    assert!(
        log.contains("its page did not load: the page stopped"),
        "{log}"
    );
    assert!(shows(cx, window, "project-prj_kagan"));
    assert!(!filled(cx, &kagan, Slot::Threads));
    assert!(!page_held(cx, WEB, "list"));
    assert!(!shows(cx, window, &frame));
}

#[gpui_kit::test]
fn a_cold_web_sidebar_opens_after_its_plugin_loads(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open_with_plugins_then(cx, |data| install_web(data, WEB, None));
    cx.simulate_window_resize(window, size(px(1400.), px(900.)));
    cx.run_until_parked();
    mount_page(
        cx,
        &kagan,
        window,
        Slot::Threads,
        WEB,
        "list",
        "ui/list.html",
    );
    let frame = web_frame(WEB, "list");
    let note = format!("{frame}-note");
    cx.update_window(window, |_, window, cx| {
        crate::ui_dispatch::render_frame(window, cx);
    })
    .unwrap();
    assert!(shows(cx, window, &note));
    assert_eq!(label(cx, window, &note), "Loading…");
    cx.run_until_parked();
    wait_until(cx, |cx| {
        shows(cx, window, &frame) && !shows(cx, window, &note)
    });
    assert_eq!(label(cx, window, &frame), "Web list");
    assert!(filled(cx, &kagan, Slot::Threads));
    assert!(page_held(cx, WEB, "list"));
    assert!(!shows(cx, window, "project-prj_kagan"));
}

#[gpui_kit::test]
fn using_the_built_in_forgets_the_replaced_web_page(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open_with_plugins_then(cx, |data| install_web(data, WEB, None));
    cx.simulate_window_resize(window, size(px(1400.), px(900.)));
    cx.run_until_parked();
    preload(cx, WEB);
    choose_page(
        cx,
        &kagan,
        window,
        Slot::Threads,
        WEB,
        "list",
        "ui/list.html",
    );
    draw(cx, window);
    let frame = web_frame(WEB, "list");
    wait_until(cx, |cx| shows(cx, window, &frame));
    assert!(page_held(cx, WEB, "list"));
    let slot = page_slot(WEB, "list");
    cx.update_window(window, |_, window, cx| {
        kagan.update(cx, |kagan, cx| {
            replace_read::use_built_in(kagan, Slot::Threads, window, cx);
        });
        assert!(!crate::kagan::page_held(&slot, cx));
    })
    .unwrap();
    cx.run_until_parked();
    assert!(shows(cx, window, "project-prj_kagan"));
    assert!(!filled(cx, &kagan, Slot::Threads));
}

#[gpui_kit::test]
fn turning_a_web_replacement_off_gives_the_built_in_back(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open_with_plugins_then(cx, |data| install_web(data, WEB, None));
    cx.simulate_window_resize(window, size(px(1400.), px(900.)));
    cx.run_until_parked();
    preload(cx, WEB);
    choose_page(
        cx,
        &kagan,
        window,
        Slot::Threads,
        WEB,
        "list",
        "ui/list.html",
    );
    draw(cx, window);
    wait_until(cx, |cx| shows(cx, window, &web_frame(WEB, "list")));
    plugin_op(
        cx,
        PluginOp::Disable {
            id: PluginId(WEB.into()),
        },
    );
    wait_until(cx, |cx| shows(cx, window, "project-prj_kagan"));
    assert!(!filled(cx, &kagan, Slot::Threads));
    assert_eq!(saved(cx, Slot::Threads), json!("kagan"));
    let log = plugin_log(cx, WEB);
    assert!(
        log.contains("The replaceable sidebar is back to built-in"),
        "{log}"
    );
}
