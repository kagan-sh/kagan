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

use crate::kagan::{Kagan, replace_read};
#[cfg(unix)]
use crate::tests::kagan::repo_thread;
use crate::tests::kagan::{
    bounds_of, chord, click, label, open_with_plugins_then, pending, plugin_log, run_shell, shows,
    wait_until,
};

const WEB: &str = "dev.test.web-swap";

fn web_manifest(id: &str) -> serde_json::Value {
    json!({
        "id": id,
        "name": "Web swap",
        "version": "1.0.0",
        "kagan": ">=0.27.0",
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
            state: None,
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
