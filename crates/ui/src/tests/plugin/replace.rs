use std::path::Path;
#[cfg(unix)]
use std::path::PathBuf;

use gpui::{AnyWindowHandle, AppContext as _, Entity, TestAppContext, px, size};
use kg_core::Workspace;
use kg_domain::{
    InteractionOption, Op, OpError, OpResult, OptionRole, PluginId, PluginOp, PreferenceOp, Slot,
    ThreadId,
};
use serde_json::json;

use crate::kagan::{Kagan, replace_read};
#[cfg(unix)]
use crate::tests::kagan::repo_thread;
use crate::tests::kagan::{
    add_project, ask_yes_no, bounds_of, chord, click, focused_of, label, open_settings,
    open_with_plugins_safe_mode_then, open_with_plugins_then, pending, plugin_log, present,
    run_shell, shows, value_of, wait_until,
};
use crate::tests::plugin::{insert_plugin, plugin, write_plugin_files};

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
            {"id": "chat", "title": "Web chat", "web": "ui/chat.html", "placement": "center", "replaces": "chat", "follows": "thread"},
            {"id": "stage", "title": "Web stage", "web": "ui/stage.html", "placement": "center"}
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
        r#"import {{ context, onContextChanged }} from "kagan/host";
import {{ writeFile }} from "fs/promises";
    {record}
    (async () => {{
      for (;;) {{
        const value = await onContextChanged();
        {record_call}
      }}
    }})();

"#,
        record_call = if proof.is_some() {
            "record(value);"
        } else {
            ""
        }
    )
}

fn install_web_with(data: &Path, id: &str, source: &str) {
    let root = data.join("web-swap");
    let plugin_id = PluginId(id.into());
    write_plugin_files(&root, &web_manifest(id), source);
    let ui = root.join("ui");
    std::fs::create_dir(&ui).unwrap();
    for file in ["list.html", "diff.html", "chat.html", "stage.html"] {
        std::fs::write(ui.join(file), "<p>page</p>").unwrap();
    }
    let dir = kg_core::plugin_data_dir(data, &plugin_id);
    std::fs::create_dir_all(dir).unwrap();
    insert_plugin(
        data,
        &plugin(
            id,
            root,
            json!({"powers": {"areas": ["threads", "chat"]}, "downloads": {}, "folders": {}}),
        ),
    );
}

fn install_web(data: &Path, id: &str, proof: Option<&Path>) {
    install_web_with(data, id, &web_source(proof));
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

fn open_web_page(
    cx: &mut TestAppContext,
    slot: Slot,
    id: &str,
    page: &str,
) -> (
    Entity<crate::kagan::Kagan>,
    AnyWindowHandle,
    tempfile::TempDir,
) {
    let (kagan, window, data) = open_with_plugins_then(cx, |data| install_web(data, WEB, None));
    cx.simulate_window_resize(window, size(px(1400.), px(900.)));
    cx.run_until_parked();
    preload(cx, WEB);
    choose_page(cx, &kagan, window, slot, WEB, id, page);
    (kagan, window, data)
}

fn ask(cx: &mut TestAppContext, thread: &ThreadId) -> kg_domain::PendingInteraction {
    let asking = crate::tests::kagan::ask_yes_no(cx, thread, "Keep going?");
    asking.detach();
    wait_until(cx, |cx| !pending(cx, thread).is_empty());
    pending(cx, thread).remove(0)
}

#[cfg(target_os = "macos")]
#[gpui::test]
fn a_web_sidebar_takes_the_use_built_in_chord_from_its_page(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open_web_page(cx, Slot::Threads, "list", "ui/list.html");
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
fn open_web_review(
    cx: &mut TestAppContext,
    kagan: &Entity<Kagan>,
    window: AnyWindowHandle,
    data: &Path,
) -> String {
    cx.simulate_window_resize(window, size(px(1400.), px(900.)));
    cx.run_until_parked();
    preload(cx, WEB);
    let (_thread, _repo) = repo_thread(cx, window, data);
    choose_page(cx, kagan, window, Slot::Review, WEB, "diff", "ui/diff.html");
    click(cx, window, "change-notes.txt");
    draw(cx, window);
    let frame = web_frame(WEB, "diff");
    wait_until(cx, |cx| shows(cx, window, &frame));
    frame
}

#[cfg(unix)]
#[gpui::test]
fn a_web_review_page_keeps_review_scoped_chords(cx: &mut TestAppContext) {
    let (kagan, window, data) = open_with_plugins_then(cx, |data| install_web(data, WEB, None));
    open_web_review(cx, &kagan, window, data.path());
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

#[gpui::test]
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
#[gpui::test]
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
    let frame = open_web_review(cx, &kagan, window, data.path());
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

#[gpui::test]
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

#[gpui::test]
fn host_open_new_thread_opens_the_new_thread_screen_for_that_project(cx: &mut TestAppContext) {
    let (kagan, window, data) = open_with_plugins_then(cx, |data| {
        install_web_with(data, WEB, "// @ts-check\n");
    });
    cx.simulate_window_resize(window, size(px(1400.), px(900.)));
    cx.run_until_parked();
    let folder = data.path().join("scoped-project");
    std::fs::create_dir_all(&folder).unwrap();
    let project = add_project(cx, &folder);
    cx.run_until_parked();
    std::fs::write(
        data.path().join("web-swap").join("main.js"),
        format!(
            r#"import {{ openNewThread }} from "kagan/host";
openNewThread({{ projectId: "{}" }}).catch(() => {{}});
"#,
            project.id.0
        ),
    )
    .unwrap();
    preload(cx, WEB);
    wait_until(cx, |cx| {
        cx.update(|cx| crate::kagan::screen_read::start_project(kagan.read(cx)))
            == Some(project.id.clone())
    });
    assert_eq!(
        label(cx, window, "start-prompt"),
        format!("New thread in {}", project.name)
    );
}

#[gpui::test]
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

#[gpui::test]
fn a_web_replacement_whose_page_cannot_be_served_gives_the_built_in_back(cx: &mut TestAppContext) {
    let (kagan, window, data) = open_web_page(cx, Slot::Threads, "list", "ui/list.html");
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

#[gpui::test]
fn a_web_page_that_stops_gives_the_built_in_back(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open_web_page(cx, Slot::Threads, "list", "ui/list.html");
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
        "its page did not load: The page stopped.",
    );
    let log = plugin_log(cx, WEB);
    assert!(log.contains("the page stopped"), "{log}");
    assert!(
        log.contains(WEB),
        "the plugin log keeps the plugin id: {log}"
    );
    assert!(shows(cx, window, "project-prj_kagan"));
    assert!(!filled(cx, &kagan, Slot::Threads));
    assert!(!page_held(cx, WEB, "list"));
    assert!(!shows(cx, window, &frame));
}

#[gpui::test]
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

#[gpui::test]
fn using_the_built_in_forgets_the_replaced_web_page(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open_web_page(cx, Slot::Threads, "list", "ui/list.html");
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

#[gpui::test]
fn turning_a_web_replacement_off_gives_the_built_in_back(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open_web_page(cx, Slot::Threads, "list", "ui/list.html");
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

fn raise_approval(cx: &mut TestAppContext, thread: &ThreadId, title: &str) -> String {
    let options = vec![
        InteractionOption {
            id: "decline".into(),
            label: "Cancel".into(),
            description: None,
            role: Some(OptionRole::Safe),
        },
        InteractionOption {
            id: "approve".into(),
            label: "Allow".into(),
            description: None,
            role: Some(OptionRole::Primary),
        },
    ];
    let asked = cx.update(|cx| {
        kg_core::Workspace::ask_for_person(Some(thread), None, title.into(), options, cx)
    });
    asked.detach();
    wait_until(cx, |cx| !pending(cx, thread).is_empty());
    pending(cx, thread).remove(0).id.0
}

fn open_center_web(cx: &mut TestAppContext) -> (AnyWindowHandle, ThreadId, tempfile::TempDir) {
    let (_kagan, window, data) = open_with_plugins_then(cx, |data| install_web(data, WEB, None));
    cx.simulate_window_resize(window, size(px(1400.), px(900.)));
    cx.run_until_parked();
    preload(cx, WEB);
    let thread = run_shell(cx);
    wait_until(cx, |cx| shows(cx, window, &format!("thread-{}", thread.0)));
    click(cx, window, &format!("thread-{}", thread.0));
    run(
        cx,
        Op::Surface(kg_domain::SurfaceOp::Open {
            plugin: PluginId(WEB.into()),
            id: "stage".into(),
        }),
    )
    .unwrap();
    draw(cx, window);
    wait_until(cx, |cx| shows(cx, window, &web_frame(WEB, "stage")));
    (window, thread, data)
}

#[gpui::test]
fn a_center_web_page_docks_the_approval_strip_above_its_frame(cx: &mut TestAppContext) {
    let (window, thread, _data) = open_center_web(cx);
    let frame = web_frame(WEB, "stage");
    assert!(!shows(cx, window, "approval-strip"));

    let id = raise_approval(cx, &thread, "Allow the command?");
    wait_until(cx, |cx| shows(cx, window, "approval-strip"));
    assert_eq!(label(cx, window, "approval-strip"), "Approval needed");
    let strip = bounds_of(cx, window, "approval-strip");
    let frame_box = bounds_of(cx, window, &frame);
    let body = bounds_of(cx, window, &format!("panel-{WEB}-stage-body"));
    assert!(strip.size.height.as_f32() > 0.);
    assert!(
        strip.origin.y.as_f32() + strip.size.height.as_f32() <= frame_box.origin.y.as_f32() + 0.5,
        "the strip {strip:?} does not sit above the web frame {frame_box:?}"
    );
    assert!(!strip.intersects(&frame_box));
    assert!(!strip.intersects(&body));

    click(cx, window, "approval-strip");
    wait_until(cx, |cx| {
        focused_of(cx, window, &format!("answer-{id}-decline")) == Some(true)
    });
    assert!(shows(cx, window, "surface-page"));
    assert!(shows(cx, window, &frame));

    cx.simulate_keystrokes(window, &chord("FocusTerminal"));
    cx.run_until_parked();
    draw(cx, window);
    assert!(shows(cx, window, "surface-page"));
    assert!(shows(cx, window, &frame));
    assert_eq!(
        focused_of(cx, window, &format!("answer-{id}-decline")),
        Some(true)
    );
}

#[gpui::test]
fn a_web_chat_docks_the_approval_strip_and_focuses_its_native_card(cx: &mut TestAppContext) {
    use super::chat::{CHAT, seed};
    let (kagan, window, _data) = open_with_plugins_then(cx, |data| {
        seed(data);
        install_web(data, WEB, None);
    });
    cx.simulate_window_resize(window, size(px(1400.), px(900.)));
    cx.run_until_parked();
    preload(cx, WEB);
    click(cx, window, &format!("thread-{CHAT}"));
    wait_until(cx, |cx| shows(cx, window, "chat-transcript"));
    choose_page(cx, &kagan, window, Slot::Chat, WEB, "chat", "ui/chat.html");
    draw(cx, window);
    let frame = web_frame(WEB, "chat");
    wait_until(cx, |cx| shows(cx, window, &frame));
    assert!(!shows(cx, window, "approval-strip"));

    let chat = ThreadId(CHAT.into());
    let id = raise_approval(cx, &chat, "Allow the command?");
    wait_until(cx, |cx| shows(cx, window, "approval-strip"));
    wait_until(cx, |cx| shows(cx, window, &format!("chat-approval-{id}")));
    let strip = bounds_of(cx, window, "approval-strip");
    let frame_box = bounds_of(cx, window, &frame);
    assert!(
        strip.origin.y.as_f32() + strip.size.height.as_f32() <= frame_box.origin.y.as_f32() + 0.5,
        "the strip {strip:?} does not sit above the web frame {frame_box:?}"
    );
    assert!(!strip.intersects(&frame_box));

    cx.simulate_keystrokes(window, &chord("FocusTerminal"));
    cx.run_until_parked();
    wait_until(cx, |cx| {
        focused_of(cx, window, &format!("answer-chat-{id}-decline")) == Some(true)
    });
    assert!(shows(cx, window, &frame));
    assert!(filled(cx, &kagan, Slot::Chat));
    assert!(shows(cx, window, &format!("chat-approval-{id}")));
}

#[gpui::test]
fn a_pending_question_over_a_center_web_page_focuses_its_drawer_card(cx: &mut TestAppContext) {
    let (window, thread, _data) = open_center_web(cx);
    let frame = web_frame(WEB, "stage");

    let asked = ask_yes_no(cx, &thread, "Keep going?");
    asked.detach();
    wait_until(cx, |cx| !pending(cx, &thread).is_empty());
    let id = pending(cx, &thread).remove(0).id.0;
    wait_until(cx, |cx| shows(cx, window, "approval-strip"));
    assert_eq!(label(cx, window, "approval-strip"), "Question waiting");

    click(cx, window, "approval-strip");
    wait_until(cx, |cx| shows(cx, window, &format!("ask-card-{id}")));
    wait_until(cx, |cx| {
        focused_of(cx, window, &format!("ask-card-{id}")) == Some(true)
    });
    assert!(shows(cx, window, "surface-page"));
    assert!(shows(cx, window, &frame));
}

fn plugin_records(cx: &mut TestAppContext) -> Vec<kg_domain::Plugin> {
    let OpResult::Plugins(list) = run(cx, Op::Plugin(PluginOp::List)).unwrap() else {
        panic!("plugins")
    };
    list
}

fn assert_safe_mode_banner(cx: &mut TestAppContext, window: AnyWindowHandle, forced: bool) {
    open_settings(cx, window);
    click(cx, window, "settings-section-installed");
    cx.run_until_parked();
    assert_eq!(
        label(cx, window, "setting-row-safe-mode"),
        "Safe mode is on — plugins are paused"
    );
    let note = if forced {
        "Started with --safe-mode. Restart kagan without it to turn plugins back on; grants and data are kept."
    } else {
        "No plugin runs and built-in views fill the slots. Grants and data are kept."
    };
    assert_eq!(label(cx, window, "setting-row-safe-mode-note"), note);
    assert_eq!(present(cx, window, "plugin-safe-mode"), !forced);
    if !forced {
        assert_eq!(
            value_of(cx, window, "plugin-safe-mode").as_deref(),
            Some("on")
        );
    }
}

#[gpui::test]
fn safe_mode_forces_built_in_slots_keeps_grants_and_data_and_the_banner_turns_it_off(
    cx: &mut TestAppContext,
) {
    let (kagan, window, data) = open_web_page(cx, Slot::Threads, "list", "ui/list.html");
    draw(cx, window);
    wait_until(cx, |cx| shows(cx, window, &web_frame(WEB, "list")));
    let before = plugin_records(cx);
    let data_file = kg_core::plugin_data_dir(data.path(), &PluginId(WEB.into())).join("kept.txt");
    std::fs::create_dir_all(data_file.parent().unwrap()).unwrap();
    std::fs::write(&data_file, "kept").unwrap();

    run(
        cx,
        Op::Preference(PreferenceOp::Set {
            key: kg_domain::prefs::PLUGIN_SAFE_MODE.into(),
            value: json!(true),
        }),
    )
    .unwrap();
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "project-prj_kagan"));
    assert!(!filled(cx, &kagan, Slot::Threads));
    assert!(!shows(cx, window, &web_frame(WEB, "list")));
    assert_eq!(saved(cx, Slot::Threads), json!(WEB));
    assert_eq!(plugin_records(cx), before);
    assert_eq!(std::fs::read_to_string(&data_file).unwrap(), "kept");

    assert_safe_mode_banner(cx, window, false);
    click(cx, window, "plugin-safe-mode");
    wait_until(cx, |cx| {
        cx.read(|cx| {
            let host = kg_plugins::PluginHost::global(cx);
            let host = host.read(cx);
            !host.safe_mode()
                && !host.plugins_paused()
                && kg_plugins::contributions(cx)
                    .is_ok_and(|list| list.iter().any(|(id, _)| id == &PluginId(WEB.into())))
        })
    });
    assert_eq!(label(cx, window, "setting-row-safe-mode"), "Safe mode");
    assert_eq!(
        value_of(cx, window, "plugin-safe-mode").as_deref(),
        Some("off")
    );
    assert_eq!(saved(cx, Slot::Threads), json!(WEB));
}

#[gpui::test]
fn the_safe_mode_preference_applies_when_the_window_starts(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open_with_plugins_then(cx, |data| {
        install_web(data, WEB, None);
        let store = kg_store::Store::open(data.join("kagan.sqlite3")).unwrap();
        store.set_setting("slot.threads", &json!(WEB)).unwrap();
        store
            .set_setting(kg_domain::prefs::PLUGIN_SAFE_MODE, &json!(true))
            .unwrap();
    });
    cx.simulate_window_resize(window, size(px(1400.), px(900.)));
    cx.run_until_parked();
    assert!(shows(cx, window, "project-prj_kagan"));
    assert!(!shows(cx, window, &web_frame(WEB, "list")));
    assert!(!filled(cx, &kagan, Slot::Threads));
    assert_eq!(saved(cx, Slot::Threads), json!(WEB));

    assert_safe_mode_banner(cx, window, false);
}

#[gpui::test]
fn the_safe_mode_flag_shows_restart_copy_without_turning_off_button(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_safe_mode_then(cx, |data| {
        install_web(data, WEB, None);
    });
    assert_safe_mode_banner(cx, window, true);
}
