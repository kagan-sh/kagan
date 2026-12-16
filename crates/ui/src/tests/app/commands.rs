#[cfg(unix)]
use std::cell::RefCell;
#[cfg(unix)]
use std::rc::Rc;

#[cfg(unix)]
use crate::kagan::commands::found as commands_found;
use crate::kagan::commands::search as commands_search;
use crate::kagan::commands::state as commands_state;
use crate::kagan::{Kagan, screen_read};
use gpui_kit::component::input::InputEvent;
use gpui_kit::component::kbd::Kbd;
use gpui_kit::{AnyWindowHandle, AppContext as _, ElementId, Entity, TestAppContext, px, size};
use kg_core::Workspace;
#[cfg(unix)]
use kg_domain::UiOp;
use kg_domain::{KeyPlatform, KeymapOp, Op, OpResult, WindowOp};
#[cfg(unix)]
use kg_domain::{Link, Plugin, PluginId, Thread, ThreadId, ThreadOp, ThreadStatus, Timestamp};

use crate::tests::kagan::{
    chord, click, focused_name, install_navigator, label, open, open_with_plugins_then, press_key,
    shows, value_of, wait_until,
};
#[cfg(unix)]
use crate::tests::kagan::{
    grid_text, plugin_log, press, release, role_of, run_shell, shown, thread_record,
};
use crate::tests::plugin::panels::disabled_of;

#[cfg(unix)]
fn install_header(data: &std::path::Path) {
    install_header_plugin(
        data,
        "dev.kagan.header",
        "Header",
        &[
            (
                "handoff",
                "Hand off",
                true,
                false,
                Some("secondary-shift-v"),
            ),
            (
                "ship",
                "Ship it now please",
                true,
                false,
                Some("secondary-shift-u"),
            ),
            ("quiet", "Quiet", false, false, None),
        ],
    );
}

#[cfg(unix)]
fn install_header_plugin(
    data: &std::path::Path,
    id: &str,
    name: &str,
    commands: &[(&str, &str, bool, bool, Option<&str>)],
) {
    let root = data.join("plugins").join(id);
    std::fs::create_dir_all(&root).unwrap();
    let commands = commands
        .iter()
        .map(|(command, title, header, menu, key)| {
            let mut entry = serde_json::json!({
                "id": command,
                "title": title,
                "when": "thread",
                "header": header,
                "menu": menu,
            });
            if let Some(key) = key {
                entry
                    .as_object_mut()
                    .unwrap()
                    .insert("key".into(), (*key).into());
            }
            entry
        })
        .collect::<Vec<_>>();
    let manifest = serde_json::json!({
        "id": id,
        "name": name,
        "version": "1.0.0",
        "kagan": ">=0.1.0",
        "entry": "main.js",
        "instructions": "Header command buttons on the thread title.",
        "powers": {},
        "commands": commands,
    });
    std::fs::write(root.join("kagan.json"), manifest.to_string()).unwrap();
    std::fs::write(
        root.join("main.js"),
        r#"import { View } from "gpui-kit";
import { fail, next, reply } from "kagan/jobs";
import { log } from "kagan/host";
export default class Plugin extends View {
  init(_props, cx) {
    cx.spawn(async () => {
      for (;;) {
        const job = await next();
        if (job.kind === "command") {
          log("info", `${job.command} ${job.threadId}`);
          reply(job.id, null);
        } else {
          fail(job.id, "Unknown job");
        }
      }
    });
  }
  render() { return ""; }
}
"#,
    )
    .unwrap();
    let store = kg_store::Store::open(data.join("kagan.sqlite3")).unwrap();
    store
        .insert_plugin(&Plugin {
            id: PluginId(id.into()),
            source: root.display().to_string(),
            root: dunce::canonicalize(&root).unwrap(),
            commit: None,
            enabled: true,
            approved: serde_json::json!({ "powers": {}, "downloads": {}, "folders": {} }),
            skills: Vec::new(),
            error: None,
        })
        .unwrap();
}

#[cfg(unix)]
fn seed_chat(data: &std::path::Path, id: &str, status: ThreadStatus) -> ThreadId {
    let store = kg_store::Store::open(data.join("kagan.sqlite3")).unwrap();
    let id = ThreadId(id.into());
    store
        .put_thread(&Thread {
            id: id.clone(),
            project_id: kg_domain::ProjectId("prj_kagan".into()),
            environment_id: None,
            title: "Header chat".into(),
            title_locked: false,
            provider: "opencode".into(),
            link: Link::Acp,
            status,
            visibility: kg_domain::Visibility::Visible,
            parent_thread_id: None,
            quiet: false,
            notify: kg_domain::ThreadNotify::Default,
            lifecycle_owner_thread_id: None,
            section_id: None,
            pinned: false,
            last_read_at: None,
            latest_attention_at: Timestamp(0),
            mark: kg_domain::ThreadMark::None,
            archived_at: None,
            created_at: Timestamp(0),
            updated_at: Timestamp(0),
        })
        .unwrap();
    id
}

#[cfg(unix)]
fn shows_id(cx: &mut TestAppContext, window: AnyWindowHandle, id: &ElementId) -> bool {
    cx.update_window(window, |_, window, _| {
        crate::ui_registry::find(window, id).is_some_and(|element| element.visible)
    })
    .unwrap()
}

#[cfg(unix)]
fn click_id(cx: &mut TestAppContext, window: AnyWindowHandle, id: &ElementId) {
    cx.update_window(window, |_, window, cx| {
        crate::ui_dispatch::click(window, id, cx).unwrap_or_else(|error| panic!("{id}: {error}"));
    })
    .unwrap();
    cx.run_until_parked();
}

#[cfg(unix)]
fn hint_of_id(cx: &mut TestAppContext, window: AnyWindowHandle, id: &ElementId) -> Option<String> {
    cx.update_window(window, |_, window, _| {
        crate::ui_registry::find(window, id)
            .and_then(|element| element.hint.as_deref().map(str::to_owned))
    })
    .unwrap()
}

#[cfg(unix)]
fn bounds_of(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    id: &ElementId,
) -> Option<(f32, f32, f32, f32)> {
    cx.update_window(window, |_, window, _| {
        crate::ui_registry::find(window, id).map(|element| {
            let bounds = element.bounds;
            (
                f32::from(bounds.origin.x),
                f32::from(bounds.origin.y),
                f32::from(bounds.origin.x + bounds.size.width),
                f32::from(bounds.origin.y + bounds.size.height),
            )
        })
    })
    .unwrap()
}

fn dispatch(cx: &mut TestAppContext, op: Op) -> OpResult {
    let task = cx.update(|cx| Workspace::dispatch(op, cx));
    let result = cx.foreground_executor().block_test(task).unwrap();
    cx.run_until_parked();
    result
}

fn query(cx: &mut TestAppContext, window: AnyWindowHandle, kagan: &Entity<Kagan>, text: &str) {
    let state = cx
        .update(|cx| commands_search(kagan.read(cx)))
        .expect("the command list is open");
    cx.update_window(window, |_, window, cx| {
        // A test types into the layer's field the way the person does: the value and the change.
        state.update(cx, |state, cx| {
            state.set_value(text, window, cx);
            cx.emit(InputEvent::Change);
        });
    })
    .unwrap();
    cx.run_until_parked();
}

fn hint_of(cx: &mut TestAppContext, window: AnyWindowHandle, name: &str) -> Option<String> {
    cx.update_window(window, |_, window, _| {
        crate::ui_registry::find(window, &ElementId::Name(name.to_owned().into()))
            .and_then(|element| element.hint.as_deref().map(str::to_owned))
    })
    .unwrap()
}

fn keys(chord: &str) -> String {
    chord
        .split_whitespace()
        .map(|key| Kbd::format(&kg_core::parse_chord(key, KeyPlatform::host()).unwrap()))
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(unix)]
fn terminal_focused(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    kagan: &Entity<Kagan>,
) -> bool {
    cx.update_window(window, |_, window, cx| {
        screen_read::terminal_focused(kagan.read(cx), window, cx)
    })
    .unwrap()
}

#[cfg(unix)]
fn rename(cx: &mut TestAppContext, id: &ThreadId, title: &str) {
    dispatch(
        cx,
        Op::Thread(ThreadOp::Rename {
            id: id.clone(),
            title: title.into(),
        }),
    );
}

#[cfg(unix)]
fn type_line(cx: &mut TestAppContext, id: &ThreadId, text: &str) {
    dispatch(
        cx,
        Op::Thread(ThreadOp::Input {
            id: id.clone(),
            text: format!("{text}\n"),
            terminal: None,
            attachments: Vec::new(),
        }),
    );
}

#[gpui_kit::test]
fn the_command_list_filters_runs_a_command_and_closes(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    cx.simulate_keystrokes(window, &chord("OpenCommandList"));
    cx.run_until_parked();
    assert!(shows(cx, window, "command-list"));
    query(cx, window, &kagan, "new thread");
    assert!(shows(cx, window, "command-NewThread"));
    assert!(!shows(cx, window, "command-OpenSettings"));
    press_key(cx, window, "enter");
    cx.run_until_parked();
    assert!(!shows(cx, window, "command-list"));
    assert!(
        cx.update(|cx| screen_read::start_project(kagan.read(cx)))
            .is_some()
    );
}

// The layer draws its own search field, so the field that takes the typing is the one that shows
// the focus ring and the snapshot reports.
#[gpui_kit::test]
fn the_layer_shows_and_reports_the_focus_its_search_field_has(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.simulate_keystrokes(window, &chord("OpenCommandList"));
    cx.run_until_parked();
    assert_eq!(
        focused_name(cx, window).as_deref(),
        Some("command-search"),
        "the list opens on its own field, and the field reports the focus"
    );
    press_key(cx, window, "tab");
    cx.run_until_parked();
    assert_eq!(
        focused_name(cx, window).as_deref(),
        Some("command-search"),
        "Tab keeps the field in the card's ring"
    );
    // Typing reaches the field, and the rows filter by it.
    cx.simulate_input(window, "shortcut sheet");
    cx.run_until_parked();
    assert!(shows(cx, window, "command-ShortcutSheet"));
    assert!(!shows(cx, window, "command-NewThread"));
    press_key(cx, window, "enter");
    cx.run_until_parked();
    assert!(shows(cx, window, "shortcut-sheet"), "Enter ran the row");
}

#[gpui_kit::test]
fn every_list_layer_is_one_card_over_the_window_scrim(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let viewport = cx
        .update_window(window, |_, window, _| window.viewport_size())
        .unwrap();
    for (op, card) in [
        (WindowOp::CommandList, "command-list"),
        (WindowOp::SearchThreads, "command-list"),
        (WindowOp::ShortcutSheet, "shortcut-sheet"),
        (WindowOp::SavedPrompts, "command-list"),
    ] {
        dispatch(cx, Op::Window(op));
        cx.run_until_parked();
        assert!(shows(cx, window, "overlay-scrim"), "{card}: no scrim");
        let scrim = cx
            .update_window(window, |_, window, _| {
                crate::ui_registry::bounds(window, "overlay-scrim")
            })
            .unwrap()
            .expect("the scrim has bounds");
        assert_eq!(scrim.size, viewport, "{card}: the scrim covers the window");
        let bounds = cx
            .update_window(window, |_, window, _| {
                crate::ui_registry::bounds(window, card)
            })
            .unwrap()
            .unwrap_or_else(|| panic!("{card} has bounds"));
        let center = cx
            .update_window(window, |_, window, _| {
                crate::ui_registry::bounds(window, "center")
            })
            .unwrap()
            .expect("the center has bounds");
        assert_eq!(bounds.size.width, px(560.), "{card} is 560 wide");
        assert!(
            bounds.origin.y > center.origin.y,
            "{card} sits below the page's top edge"
        );
        let centre = f32::from(bounds.origin.x) + f32::from(bounds.size.width) / 2.;
        assert!(
            (centre - f32::from(viewport.width) / 2.).abs() < 0.5,
            "{card} is centred on the window: {centre} in {}",
            viewport.width
        );
        press_key(cx, window, "escape");
        cx.run_until_parked();
        assert!(
            !shows(cx, window, "overlay-scrim"),
            "{card}: Escape did not close the layer"
        );
    }
}

#[gpui_kit::test]
fn the_overlay_keeps_its_width_and_centre_in_the_narrowest_window(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.simulate_window_resize(window, gpui_kit::size(px(528.), px(720.)));
    cx.run_until_parked();
    dispatch(cx, Op::Window(WindowOp::SearchThreads));
    cx.run_until_parked();
    let card = cx
        .update_window(window, |_, window, _| {
            crate::ui_registry::bounds(window, "command-list")
        })
        .unwrap()
        .expect("the card has bounds");
    let viewport = cx
        .update_window(window, |_, window, _| window.viewport_size())
        .unwrap();
    assert_eq!(
        card.size.width,
        px(528.),
        "at the narrowest window the card gives up its last 32 points rather than clipping"
    );
    let centre = f32::from(card.origin.x) + f32::from(card.size.width) / 2.;
    assert!(
        (centre - f32::from(viewport.width) / 2.).abs() < 0.5,
        "the card stays centred on the narrow window"
    );
    assert!(
        shows(cx, window, "command-threads-empty"),
        "the list still draws inside the card"
    );
}

// The scrim takes the click: it closes the layer and the control under it never runs.
#[gpui_kit::test]
fn a_click_on_the_scrim_closes_the_layer_and_leaves_the_control_beneath(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    assert_eq!(
        value_of(cx, window, "left-sidebar-toggle").as_deref(),
        Some("shown")
    );
    dispatch(cx, Op::Window(WindowOp::CommandList));
    cx.run_until_parked();
    click(cx, window, "left-sidebar-toggle");
    cx.run_until_parked();
    assert!(!shows(cx, window, "command-list"), "the layer closed");
    assert_eq!(
        value_of(cx, window, "left-sidebar-toggle").as_deref(),
        Some("shown"),
        "the toggle under the scrim did not run"
    );
}

// A list that runs past its cap fades the row it cuts at the footer's top edge.
#[gpui_kit::test]
fn the_list_footer_fades_the_row_it_cuts(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    dispatch(cx, Op::Window(WindowOp::CommandList));
    cx.run_until_parked();
    assert!(shows(cx, window, "overlay-fade"), "the cut row fades");
    let fade = cx
        .update_window(window, |_, window, _| {
            crate::ui_registry::bounds(window, "overlay-fade")
        })
        .unwrap()
        .expect("the fade has bounds");
    let footer = cx
        .update_window(window, |_, window, _| {
            crate::ui_registry::bounds(window, "overlay-footer")
        })
        .unwrap()
        .expect("the footer has bounds");
    assert_eq!(
        fade.bottom(),
        footer.top(),
        "the fade ends where the footer starts"
    );
}

// A toast is a window transient: it draws over the layer and takes its own clicks.
#[gpui_kit::test]
fn a_toast_stays_above_the_layer_and_takes_its_click(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    press_key(cx, window, &chord("NextThreadNeedingYou"));
    cx.run_until_parked();
    assert!(shows(cx, window, "toast"));
    dispatch(cx, Op::Window(WindowOp::CommandList));
    cx.run_until_parked();
    assert!(
        shows(cx, window, "toast"),
        "the toast is drawn over the layer"
    );
    click(cx, window, "toast-dismiss");
    cx.run_until_parked();
    assert!(
        !shows(cx, window, "toast"),
        "the toast's close took the click"
    );
    assert!(shows(cx, window, "command-list"), "the layer stayed open");
}

#[gpui_kit::test]
fn the_command_list_opens_the_new_plugin_ask(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    cx.simulate_keystrokes(window, &chord("OpenCommandList"));
    cx.run_until_parked();
    query(cx, window, &kagan, "new plugin");
    assert!(shows(cx, window, "command-NewPlugin"));
    press_key(cx, window, "enter");
    cx.run_until_parked();
    assert!(!shows(cx, window, "command-list"));
    wait_until(cx, |cx| shows(cx, window, "plugin-ask"));
}

#[gpui_kit::test]
fn the_op_opens_the_command_list_and_escape_closes_it(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    dispatch(cx, Op::Window(WindowOp::CommandList));
    assert!(shows(cx, window, "command-list"));
    press_key(cx, window, "escape");
    cx.run_until_parked();
    assert!(!shows(cx, window, "command-list"));
}

#[cfg(unix)]
#[gpui_kit::test]
fn the_command_list_copies_the_shown_threads_id(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.simulate_keystrokes(window, &chord("OpenCommandList"));
    cx.run_until_parked();
    query(cx, window, &kagan, "copy thread id");
    assert!(shows(cx, window, "command-CopyThreadId"));
    assert_eq!(
        value_of(cx, window, "command-CopyThreadId"),
        Some(keys(&chord("CopyThreadId")))
    );
    press_key(cx, window, "enter");
    cx.run_until_parked();

    assert_eq!(
        cx.update(|cx| cx.read_from_clipboard())
            .and_then(|item| item.text()),
        Some(id.to_string())
    );
}

#[cfg(unix)]
#[gpui_kit::test]
fn escape_closes_the_list_with_text_typed_and_gives_the_terminal_back(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    assert!(terminal_focused(cx, window, &kagan));
    cx.simulate_keystrokes(window, &chord("OpenCommandList"));
    cx.run_until_parked();
    assert!(!terminal_focused(cx, window, &kagan));
    query(cx, window, &kagan, "stop");
    press_key(cx, window, "escape");
    cx.run_until_parked();
    assert!(!shows(cx, window, "command-list"));
    assert!(terminal_focused(cx, window, &kagan));
}

#[gpui_kit::test]
fn a_command_that_needs_a_thread_is_greyed_with_the_reason(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    dispatch(cx, Op::Window(WindowOp::CommandList));
    query(cx, window, &kagan, "stop thread");
    assert_eq!(disabled_of(cx, window, "command-StopThread"), Some(true));
    assert_eq!(
        hint_of(cx, window, "command-StopThread").as_deref(),
        Some("Open a thread first.")
    );
    press_key(cx, window, "enter");
    cx.run_until_parked();
    assert!(shows(cx, window, "command-list"));
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_chat_only_command_is_greyed_in_a_terminal_thread(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    dispatch(cx, Op::Window(WindowOp::CommandList));
    query(cx, window, &kagan, "send chat");
    assert_eq!(
        disabled_of(cx, window, "command-SendChat"),
        Some(true),
        "Send chat is enabled where it cannot run"
    );
    assert_eq!(
        hint_of(cx, window, "command-SendChat").as_deref(),
        Some("Open a chat first.")
    );
}

#[gpui_kit::test]
fn a_saved_prompt_command_says_how_to_reach_it(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    dispatch(cx, Op::Window(WindowOp::CommandList));
    query(cx, window, &kagan, "saved");
    for command in [
        "command-StarSavedPrompt",
        "command-NewSavedPrompt",
        "command-DeleteSavedPrompt",
        "command-SaveSavedPrompt",
    ] {
        assert_eq!(
            disabled_of(cx, window, command),
            Some(true),
            "{command} is enabled where it cannot run"
        );
        assert_eq!(
            hint_of(cx, window, command).as_deref(),
            Some("Open Saved prompts first."),
            "{command} does not say why"
        );
    }
}

#[gpui_kit::test]
fn a_command_shows_its_saved_key(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    dispatch(
        cx,
        Op::Keymap(KeymapOp::Set {
            action: "NewThread".into(),
            key: "alt-j".into(),
            reset: false,
            replace: false,
        }),
    );
    dispatch(cx, Op::Window(WindowOp::CommandList));
    query(cx, window, &kagan, "new thread");
    assert_eq!(
        value_of(cx, window, "command-NewThread"),
        Some(keys("alt-j"))
    );
}

#[gpui_kit::test]
fn the_window_actions_without_a_row_stay_in_the_command_list(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    dispatch(cx, Op::Window(WindowOp::CommandList));
    query(cx, window, &kagan, "zoom");
    assert!(
        shows(cx, window, "command-Zoom"),
        "Zoom is not a Settings row, so the command list must run it"
    );
}

// The docs need a door inside the window, because the menu bar that holds the other one is macOS
// only; the keyboard reaches it by name and Enter from the command list.
#[gpui_kit::test]
fn the_command_list_opens_the_docs(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    cx.simulate_keystrokes(window, &chord("OpenCommandList"));
    cx.run_until_parked();
    query(cx, window, &kagan, "docs");
    assert!(shows(cx, window, "command-Docs"), "the Help row is listed");
    press_key(cx, window, "enter");
    assert_eq!(cx.opened_url().as_deref(), Some(crate::about::DOCS));
}

#[gpui_kit::test]
fn a_command_with_no_default_key_is_listed_and_takes_one(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    dispatch(cx, Op::Window(WindowOp::CommandList));
    query(cx, window, &kagan, "save diagnostics");
    assert!(shows(cx, window, "command-SaveDiagnostics"));
    assert_eq!(
        value_of(cx, window, "command-SaveDiagnostics"),
        Some(String::new()),
        "a keyless command shows no key"
    );
    press_key(cx, window, "escape");
    dispatch(
        cx,
        Op::Keymap(KeymapOp::Set {
            action: "SaveDiagnostics".into(),
            key: "f3".into(),
            reset: false,
            replace: false,
        }),
    );
    let saved = cx.update(|cx| {
        Workspace::global(cx)
            .read(cx)
            .keymap()
            .binding("SaveDiagnostics")
            .map(str::to_owned)
    });
    assert_eq!(saved.as_deref(), Some("f3"));
}

#[gpui_kit::test]
fn rename_thread_shows_its_f2_key(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    dispatch(cx, Op::Window(WindowOp::CommandList));
    query(cx, window, &kagan, "rename thread");
    assert_eq!(
        value_of(cx, window, "command-RenameThread"),
        Some(keys(&chord("RenameThread")))
    );
}

// The layer's rows take the same 28 and 44 points as a sidebar row, not the kit's taller default.
#[gpui_kit::test]
fn the_layer_rows_keep_the_28_and_44_point_rhythm(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let top = |cx: &mut TestAppContext, name: &str| {
        cx.update_window(window, |_, window, _| {
            crate::ui_registry::bounds(window, name).map(|bounds| bounds.origin.y.as_f32())
        })
        .unwrap()
        .unwrap_or_else(|| panic!("{name} has bounds"))
    };
    dispatch(cx, Op::Window(WindowOp::CommandList));
    cx.run_until_parked();
    // The row heights are the gaps between neighbouring rows' tops: New thread is one line,
    // Stop thread and Cancel the agent's reply each hold a name over a reason.
    assert_eq!(
        top(cx, "command-StopThread") - top(cx, "command-NewThread"),
        28.,
        "a one-line row"
    );
    assert_eq!(
        top(cx, "command-CancelTurn") - top(cx, "command-StopThread"),
        44.,
        "a name over its reason makes a two-line row"
    );
}

#[gpui_kit::test]
fn the_command_list_lists_itself_and_prints_its_key(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    dispatch(cx, Op::Window(WindowOp::CommandList));
    query(cx, window, &kagan, "command list");
    assert!(shows(cx, window, "command-OpenCommandList"));
    assert_eq!(
        value_of(cx, window, "command-OpenCommandList"),
        Some(keys(&chord("OpenCommandList")))
    );
    assert_eq!(
        value_of(cx, window, "command-list-footer"),
        Some(keys(&chord("OpenCommandList"))),
        "the footer prints the list's own key"
    );
}

#[gpui_kit::test]
fn the_shortcut_sheet_lists_every_key_and_closes(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    cx.simulate_keystrokes(window, &chord("ShortcutSheet"));
    cx.run_until_parked();
    assert!(shows(cx, window, "shortcut-sheet"));
    assert_eq!(
        value_of(cx, window, "sheet-NewThread"),
        Some(keys(&chord("NewThread")))
    );
    for (text, name) in [
        ("cancel the agent", "CancelTurn"),
        ("next thread needing", "NextThreadNeedingYou"),
    ] {
        query(cx, window, &kagan, text);
        assert_eq!(
            value_of(cx, window, &format!("sheet-{name}")),
            Some(keys(&chord(name))),
            "{name} shows its key"
        );
    }
    query(cx, window, &kagan, "save diagnostics");
    assert!(
        !shows(cx, window, "sheet-SaveDiagnostics"),
        "a command with no key is not a key"
    );
    query(cx, window, &kagan, &keys(&chord("NextThreadNeedingYou")));
    assert!(shows(cx, window, "sheet-NextThreadNeedingYou"));
    assert!(!shows(cx, window, "sheet-OpenCommandList"));
    press_key(cx, window, "escape");
    cx.run_until_parked();
    assert!(!shows(cx, window, "shortcut-sheet"));
}

// C28: a long list is reachable a page at a time, and PageUp pages back.
#[gpui_kit::test]
fn a_page_key_moves_the_shortcut_sheet_a_page_and_scrolls_it(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    cx.simulate_keystrokes(window, &chord("ShortcutSheet"));
    cx.run_until_parked();
    let state = cx
        .update(|cx| commands_state(kagan.read(cx)))
        .expect("the sheet is open");
    let selected = |cx: &mut TestAppContext| {
        cx.update(|cx| state.read(cx).selected_index().map(|index| index.row))
    };
    assert_eq!(
        selected(cx),
        None,
        "a read-only sheet opens with no row chosen"
    );
    assert!(shows(cx, window, "sheet-Bigger"));
    press_key(cx, window, "pagedown");
    cx.run_until_parked();
    assert_eq!(
        selected(cx),
        Some(13),
        "a page is the fourteen rows the card shows"
    );
    // A second page passes what the first showed, so the list scrolled rather than standing still.
    press_key(cx, window, "pagedown");
    cx.run_until_parked();
    assert!(
        !shows(cx, window, "sheet-Bigger"),
        "the list did not scroll"
    );
    press_key(cx, window, "pageup");
    cx.run_until_parked();
    assert_eq!(selected(cx), Some(13), "PageUp pages back");
    // An empty list has no row to page, and says so.
    query(cx, window, &kagan, "no key is spelled like this");
    press_key(cx, window, "pagedown");
    cx.run_until_parked();
    assert!(shows(cx, window, "shortcut-sheet-empty"));
    assert_eq!(selected(cx), None);
}

// C28: a page counts the rows it crosses, so the greyed rows still count one each and a page of
// the rows the card shows stops on the first row it does not show.
#[cfg(unix)]
#[gpui_kit::test]
fn a_page_key_counts_the_greyed_rows_it_crosses(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    dispatch(cx, Op::Window(WindowOp::CommandList));
    cx.run_until_parked();
    let state = cx
        .update(|cx| commands_state(kagan.read(cx)))
        .expect("the command list is open");
    let selected = |cx: &mut TestAppContext| {
        cx.update(|cx| state.read(cx).selected_index().map(|index| index.row))
    };
    assert_eq!(disabled_of(cx, window, "command-CancelTurn"), Some(true));
    assert_eq!(disabled_of(cx, window, "command-SendChat"), Some(true));
    assert_eq!(selected(cx), Some(0), "the list opens on its first row");
    // Thirteen rows fit the card, and the greyed pair spends a row each, so the page lands on
    // Thread 4 (the first row the card did not show) and not on Thread 6.
    press_key(cx, window, "pagedown");
    cx.run_until_parked();
    assert_eq!(selected(cx), Some(13), "the page passed Thread 4");
    press_key(cx, window, "pageup");
    cx.run_until_parked();
    assert_eq!(selected(cx), Some(0), "PageUp pages back to the first row");
}

// Escape closes the sheet from outside its card too: F6 moves the keyboard to another section
// while the sheet stays drawn, and the close key must not depend on the card holding the keyboard.
#[cfg(unix)]
#[gpui_kit::test]
fn escape_closes_the_shortcut_sheet_after_the_keyboard_leaves_it(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.simulate_keystrokes(window, &chord("ShortcutSheet"));
    cx.run_until_parked();
    assert!(shows(cx, window, "shortcut-sheet"));
    press_key(cx, window, "f6");
    assert!(shows(cx, window, "shortcut-sheet"));
    press_key(cx, window, "escape");
    cx.run_until_parked();
    assert!(
        !shows(cx, window, "shortcut-sheet"),
        "Escape left the sheet open after F6"
    );
}

#[gpui_kit::test]
fn the_welcome_screen_prints_the_command_list_and_sheet_keys(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let hints = format!(
        "Command list {} · All keys {}",
        keys(&chord("OpenCommandList")),
        keys(&chord("ShortcutSheet"))
    );
    assert_eq!(value_of(cx, window, "welcome-keys"), Some(hints));
    dispatch(
        cx,
        Op::Keymap(KeymapOp::Set {
            action: "OpenCommandList".into(),
            key: "f3".into(),
            reset: false,
            replace: false,
        }),
    );
    cx.run_until_parked();
    let hints = value_of(cx, window, "welcome-keys").unwrap();
    assert!(hints.contains("F3"), "{hints}");
}

#[gpui_kit::test]
fn a_shortcut_in_another_context_still_shows_its_key(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    dispatch(cx, Op::Window(WindowOp::CommandList));
    query(cx, window, &kagan, "cancel the agent");
    assert_eq!(
        value_of(cx, window, "command-CancelTurn"),
        Some(keys(&chord("CancelTurn"))),
        "a chat key is listed while no chat has the keyboard"
    );
    query(cx, window, &kagan, "next thread needing");
    assert_eq!(
        value_of(cx, window, "command-NextThreadNeedingYou"),
        Some(keys(&chord("NextThreadNeedingYou")))
    );
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_plugin_command_shows_under_its_plugin_with_its_key(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open_with_plugins_then(cx, install_navigator);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    dispatch(cx, Op::Window(WindowOp::CommandList));
    query(cx, window, &kagan, "show");
    assert_eq!(
        value_of(cx, window, "command-dev.kagan.navigator-show"),
        Some(keys("secondary-alt-y"))
    );
    query(cx, window, &kagan, "probe");
    assert_eq!(
        value_of(cx, window, "command-dev.kagan.navigator-probe"),
        Some(String::new())
    );
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_greyed_plugin_command_still_shows_its_key(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open_with_plugins_then(cx, install_navigator);
    dispatch(cx, Op::Window(WindowOp::CommandList));
    query(cx, window, &kagan, "show");
    assert_eq!(
        disabled_of(cx, window, "command-dev.kagan.navigator-show"),
        Some(true)
    );
    assert_eq!(
        value_of(cx, window, "command-dev.kagan.navigator-show"),
        Some(keys("secondary-alt-y")),
        "the reason it cannot run does not hide its key"
    );
}

#[cfg(unix)]
#[gpui_kit::test]
fn thread_search_finds_a_title_and_terminal_text_without_escape_codes(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let titled = run_shell(cx);
    rename(cx, &titled, "Alpha build");
    let printed = run_shell(cx);
    type_line(cx, &printed, "printf '\\033[31mRED\\033[0mTEXT-%s\\n' done");
    wait_until(cx, |cx| {
        cx.update(|cx| Workspace::global(cx).read(cx).grid(&printed, None))
            .is_some_and(|grid| {
                grid.lines.iter().any(|line| {
                    line.iter()
                        .map(|cell| cell.c)
                        .collect::<String>()
                        .contains("REDTEXT-done")
                })
            })
    });

    cx.simulate_keystrokes(window, &chord("SearchThreads"));
    cx.run_until_parked();
    query(cx, window, &kagan, "ALPHA");
    wait_until(cx, |cx| shows(cx, window, &format!("found-{}", titled.0)));

    query(cx, window, &kagan, "redtext-done");
    let row = format!("found-{}", printed.0);
    wait_until(cx, |cx| shows(cx, window, &row));
    let snippet = value_of(cx, window, &row).unwrap();
    assert!(snippet.contains("REDTEXT-done"), "{snippet}");
    assert!(!snippet.contains('\u{1b}'), "{snippet:?}");
}

#[cfg(unix)]
#[gpui_kit::test]
fn thread_search_with_no_query_lists_the_threads(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    dispatch(cx, Op::Window(WindowOp::SearchThreads));
    wait_until(cx, |cx| shows(cx, window, &format!("found-{}", id.0)));
    assert!(
        !shows(cx, window, "command-threads-empty"),
        "an empty query said no thread matches"
    );
    // Typing still searches: the empty list is the recent one, not a filter that never runs.
    query(cx, window, &kagan, "zzz-no-such-thread");
    wait_until(cx, |cx| shows(cx, window, "command-threads-empty"));
}

#[cfg(unix)]
#[gpui_kit::test]
fn an_archived_thread_is_found_under_its_own_heading(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let live = run_shell(cx);
    rename(cx, &live, "Bravo live");
    let archived = run_shell(cx);
    rename(cx, &archived, "Bravo old");
    dispatch(
        cx,
        Op::Thread(ThreadOp::Archive {
            id: archived.clone(),
        }),
    );
    wait_until(cx, |cx| thread_record(cx, &archived).archived_at.is_some());
    dispatch(cx, Op::Window(WindowOp::SearchThreads));
    query(cx, window, &kagan, "bravo");
    wait_until(cx, |cx| shows(cx, window, &format!("found-{}", archived.0)));
    assert_eq!(
        cx.update(|cx| commands_found(kagan.read(cx))),
        Some(vec![(live, false), (archived, true)])
    );
}

#[cfg(unix)]
#[gpui_kit::test]
fn enter_opens_the_thread_at_the_matched_line(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    type_line(cx, &id, "echo FIRST-''MARK; seq 1 300");
    wait_until(cx, |cx| {
        cx.update(|cx| Workspace::global(cx).read(cx).grid(&id, None))
            .is_some_and(|grid| {
                grid.lines
                    .iter()
                    .any(|line| line.iter().map(|cell| cell.c).collect::<String>().trim() == "300")
            })
    });
    let other = run_shell(cx);
    click(cx, window, &format!("thread-{}", other.0));
    dispatch(cx, Op::Window(WindowOp::SearchThreads));
    query(cx, window, &kagan, "first-mark");
    let row = format!("found-{}", id.0);
    wait_until(cx, |cx| shows(cx, window, &row));
    press_key(cx, window, "enter");
    wait_until(cx, |cx| shown(cx, &kagan).as_ref() == Some(&id));
    assert!(!shows(cx, window, "command-list"));
    wait_until(cx, |cx| grid_text(cx, &kagan).contains("FIRST-MARK"));
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_new_query_never_shows_the_old_results(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let first = run_shell(cx);
    rename(cx, &first, "Charlie one");
    let second = run_shell(cx);
    rename(cx, &second, "Delta two");
    dispatch(cx, Op::Window(WindowOp::SearchThreads));
    let seen: Rc<RefCell<Vec<ThreadId>>> = Rc::default();
    let _watch = cx.update(|cx| {
        let seen = seen.clone();
        cx.observe(&kagan, move |kagan, cx| {
            if let Some(found) = commands_found(kagan.read(cx)) {
                seen.borrow_mut()
                    .extend(found.into_iter().map(|(id, _)| id));
            }
        })
    });
    let state = cx.update(|cx| commands_state(kagan.read(cx))).unwrap();
    // Each update runs the query callback, but no search task runs until the executor parks.
    for text in ["charlie", "delta"] {
        cx.update_window(window, |_, window, cx| {
            state.update(cx, |state, cx| state.set_query(text, window, cx));
        })
        .unwrap();
    }
    wait_until(cx, |cx| shows(cx, window, &format!("found-{}", second.0)));
    assert!(!seen.borrow().contains(&first), "{:?}", seen.borrow());
}

#[cfg(unix)]
#[gpui_kit::test]
fn choosing_a_plugin_command_runs_it_with_the_shown_thread(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open_with_plugins_then(cx, install_navigator);
    let _other = run_shell(cx);
    let first = run_shell(cx);
    click(cx, window, &format!("thread-{}", first.0));
    dispatch(cx, Op::Window(WindowOp::CommandList));
    query(cx, window, &kagan, "show");
    click(cx, window, "command-dev.kagan.navigator-show");
    wait_until(cx, |cx| {
        shown(cx, &kagan).is_some_and(|shown| shown != first)
    });
    assert!(plugin_log(cx, "dev.kagan.navigator").contains("show ran"));
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_plugin_key_another_command_took_shows_no_key(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open_with_plugins_then(cx, install_navigator);
    dispatch(cx, Op::Window(WindowOp::CommandList));
    query(cx, window, &kagan, "clash");
    assert_eq!(
        value_of(cx, window, "command-dev.kagan.navigator-clash"),
        Some(String::new())
    );
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_command_that_keeps_focus_gives_the_terminal_back_after_enter(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    dispatch(cx, Op::Window(WindowOp::CommandList));
    query(cx, window, &kagan, "bigger terminal");
    press_key(cx, window, "enter");
    cx.run_until_parked();
    assert!(!shows(cx, window, "command-list"));
    assert!(terminal_focused(cx, window, &kagan));
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_click_outside_closes_the_list_and_gives_the_terminal_back(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    dispatch(cx, Op::Window(WindowOp::CommandList));
    assert!(shows(cx, window, "command-list"));
    let at = gpui_kit::point(gpui_kit::px(700.), gpui_kit::px(650.));
    press(cx, window, at, 1, gpui_kit::Modifiers::none());
    release(cx, window, at, 1, gpui_kit::Modifiers::none());
    cx.run_until_parked();
    assert!(!shows(cx, window, "command-list"));
    assert!(terminal_focused(cx, window, &kagan));
}

#[gpui_kit::test]
fn a_failed_search_says_why_instead_of_no_match(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    dispatch(cx, Op::Window(WindowOp::SearchThreads));
    query(
        cx,
        window,
        &kagan,
        &"x".repeat(kg_domain::SEARCH_TEXT_MAX + 1),
    );
    wait_until(cx, |cx| {
        label(cx, window, "command-threads-empty").starts_with("Search failed:")
    });
    assert!(label(cx, window, "command-threads-empty").contains("longer than"));
}

#[gpui_kit::test]
fn typing_a_plugin_name_shows_its_commands(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open_with_plugins_then(cx, install_navigator);
    dispatch(cx, Op::Window(WindowOp::CommandList));
    query(cx, window, &kagan, "navigator");
    assert!(shows(cx, window, "command-dev.kagan.navigator-show"));
    assert!(!shows(cx, window, "command-NewThread"));
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_running_chat_title_has_no_stop_and_no_plugin_buttons(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open_with_plugins_then(cx, install_header);
    let id = seed_chat(data.path(), "thr_header_title", ThreadStatus::Active);
    let pinned = dispatch(
        cx,
        Op::Thread(ThreadOp::SetPinned {
            id: id.clone(),
            pinned: false,
        }),
    );
    assert!(matches!(pinned, OpResult::Done));
    cx.run_until_parked();
    click(cx, window, &format!("thread-{}", id.0));
    wait_until(cx, |cx| shows(cx, window, "chat-transcript"));
    assert!(shows(cx, window, "thread-actions-trigger"));
    assert!(!shows(cx, window, "stop"), "the chat title bar has a Stop");
    assert!(
        !shows(cx, window, "header/dev.kagan.header/handoff")
            && !shows(cx, window, "header/dev.acme.menu/both"),
        "a plugin header command drew a title-bar button"
    );
    assert!(
        !shows(cx, window, "thread-menu/dev.kagan.header/handoff"),
        "a plugin header command is only drawn in the open menu"
    );
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_header_command_is_a_top_row_in_the_thread_menu(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_header);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    let handoff = menu_id("dev.kagan.header", "handoff");
    let quiet = menu_id("dev.kagan.header", "quiet");
    assert!(!shows_id(cx, window, &handoff));
    click(cx, window, "thread-actions-trigger");
    wait_until(cx, |cx| shows_id(cx, window, &handoff));
    assert!(!shows_id(cx, window, &quiet));
    assert_eq!(
        label(cx, window, "thread-menu/dev.kagan.header/handoff"),
        "Hand off"
    );
    assert_eq!(
        role_of(cx, window, "thread-menu/dev.kagan.header/handoff"),
        Some(gpui_kit::Role::MenuItem)
    );
    let handoff_top = bounds_of(cx, window, &handoff).expect("handoff row").1;
    let pin_top = bounds_of(cx, window, &ElementId::Name("thread-pin".into()))
        .expect("pin row")
        .1;
    assert!(
        handoff_top < pin_top,
        "the header group sits above kagan's own rows: {handoff_top} against {pin_top}"
    );
    click_id(cx, window, &handoff);
    wait_until(cx, |cx| {
        plugin_log(cx, "dev.kagan.header").contains(&format!("handoff {}", id.0))
    });
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_header_tooltip_shows_that_command_s_shortcut(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_header);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    let handoff = menu_id("dev.kagan.header", "handoff");
    let ship = menu_id("dev.kagan.header", "ship");
    click(cx, window, "thread-actions-trigger");
    wait_until(cx, |cx| {
        shows_id(cx, window, &handoff) && shows_id(cx, window, &ship)
    });
    let handoff_keys = keys("secondary-shift-v");
    let ship_keys = keys("secondary-shift-u");
    assert_eq!(
        hint_of_id(cx, window, &handoff),
        Some(format!("Hand off ({handoff_keys})"))
    );
    assert_eq!(
        hint_of_id(cx, window, &ship),
        Some(format!("Ship it now please ({ship_keys})"))
    );
}

#[cfg(unix)]
#[gpui_kit::test]
fn hyphen_joined_header_ids_stay_distinct(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, |data| {
        install_header_plugin(
            data,
            "dev.acme.header",
            "Header",
            &[("hand-off", "One", true, false, None)],
        );
        install_header_plugin(
            data,
            "dev.acme.header-hand",
            "Header hand",
            &[("off", "Two", true, false, None)],
        );
    });
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    let one = menu_id("dev.acme.header", "hand-off");
    let two = menu_id("dev.acme.header-hand", "off");
    assert_ne!(one, two);
    assert_eq!(
        match &one {
            ElementId::Name(name) => name.to_string(),
            other => panic!("menu id is a Name: {other:?}"),
        },
        "thread-menu/dev.acme.header/hand-off"
    );
    assert_eq!(
        match &two {
            ElementId::Name(name) => name.to_string(),
            other => panic!("menu id is a Name: {other:?}"),
        },
        "thread-menu/dev.acme.header-hand/off"
    );
    click(cx, window, "thread-actions-trigger");
    wait_until(cx, |cx| {
        shows_id(cx, window, &one) && shows_id(cx, window, &two)
    });
    click_id(cx, window, &one);
    wait_until(cx, |cx| {
        plugin_log(cx, "dev.acme.header").contains(&format!("hand-off {}", id.0))
    });
    click(cx, window, "thread-actions-trigger");
    wait_until(cx, |cx| shows_id(cx, window, &two));
    click_id(cx, window, &two);
    wait_until(cx, |cx| {
        plugin_log(cx, "dev.acme.header-hand").contains(&format!("off {}", id.0))
    });
}

#[cfg(unix)]
fn menu_id(plugin: &str, command: &str) -> ElementId {
    crate::kagan::header::menu_id_for(&PluginId(plugin.into()), command)
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_plugin_menu_command_runs_from_the_thread_actions_menu(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open_with_plugins_then(cx, |data| {
        install_header_plugin(
            data,
            "dev.acme.alpha",
            "Alpha",
            &[("alpha", "Alpha", false, true, None)],
        );
        install_header_plugin(
            data,
            "dev.acme.menu",
            "Menu",
            &[
                ("notes", "Notes", false, true, None),
                ("both", "Both", true, true, None),
                ("quiet", "Quiet", false, false, None),
            ],
        );
    });
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));

    let alpha = menu_id("dev.acme.alpha", "alpha");
    let notes = menu_id("dev.acme.menu", "notes");
    let both = menu_id("dev.acme.menu", "both");
    let quiet = menu_id("dev.acme.menu", "quiet");
    assert!(!shows_id(cx, window, &both));
    click(cx, window, "thread-actions-trigger");
    wait_until(cx, |cx| {
        shows_id(cx, window, &alpha) && shows_id(cx, window, &notes) && shows_id(cx, window, &both)
    });
    assert!(
        !shows_id(cx, window, &quiet),
        "a command without menu true was listed"
    );
    // A header command with menu true appears once, in the top group; menu-only rows keep
    // plugin id order, then manifest order within the plugin.
    let alpha_top = bounds_of(cx, window, &alpha).expect("alpha row").1;
    let notes_top = bounds_of(cx, window, &notes).expect("notes row").1;
    let both_top = bounds_of(cx, window, &both).expect("both row").1;
    assert!(
        both_top < alpha_top && alpha_top < notes_top,
        "rows out of order: both {both_top}, alpha {alpha_top}, notes {notes_top}"
    );
    let OpResult::Ui(snapshot) = dispatch(cx, Op::Ui(UiOp::Snapshot { window: 0 })) else {
        panic!("snapshot");
    };
    let count = snapshot
        .elements
        .iter()
        .filter(|element| element.id == format!("{both:?}"))
        .count();
    assert_eq!(count, 1, "a header+menu command was listed {count} times");

    click_id(cx, window, &notes);
    wait_until(cx, |cx| {
        plugin_log(cx, "dev.acme.menu").contains(&format!("notes {}", id.0))
    });
    assert!(!shows(cx, window, "popup-menu"), "the menu stayed open");
    let focused = cx
        .update_window(window, |_, window, cx| {
            screen_read::terminal_focused(kagan.read(cx), window, cx)
        })
        .unwrap();
    assert!(focused, "focus did not return to the terminal");
}

#[gpui_kit::test]
fn the_panels_toggle_stays_on_the_right_without_a_thread_title(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.simulate_window_resize(window, size(px(1100.), px(720.)));
    cx.run_until_parked();
    let (left_x, left_w) = crate::tests::sidebar::layout::span(cx, window, "left-sidebar-toggle")
        .expect("left toggle");
    let (right_x, right_w) =
        crate::tests::sidebar::layout::span(cx, window, "right-sidebar-toggle")
            .expect("right toggle");
    // Windows keeps caption buttons in the title bar, so the toggle sits left of 1000
    // in an 1100-wide window; the spacer still has to push it well past the left toggle.
    assert!(
        right_x > left_x + left_w + 100. && right_x + right_w > 900.,
        "left {left_x}+{left_w} right {right_x}+{right_w}"
    );
}

#[cfg(unix)]
#[gpui_kit::test]
fn the_command_list_lists_the_fork_commands_with_their_keys(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    dispatch(cx, Op::Window(WindowOp::CommandList));
    query(cx, window, &kagan, "edit and rerun");
    assert!(shows(cx, window, "command-EditMessage"));
    assert_eq!(
        value_of(cx, window, "command-EditMessage"),
        Some(keys(&chord("EditMessage")))
    );
    assert_eq!(
        disabled_of(cx, window, "command-EditMessage"),
        Some(true),
        "Edit and rerun is a chat command"
    );
    query(cx, window, &kagan, "continue in a new thread");
    assert!(shows(cx, window, "command-ContinueInNewThread"));
    assert_eq!(
        value_of(cx, window, "command-ContinueInNewThread"),
        Some(keys(&chord("ContinueInNewThread")))
    );
    assert_eq!(
        disabled_of(cx, window, "command-ContinueInNewThread"),
        Some(true),
        "Continue is a chat command"
    );
    press_key(cx, window, "escape");
    cx.simulate_keystrokes(window, &chord("ShortcutSheet"));
    cx.run_until_parked();
    query(cx, window, &kagan, "edit and rerun");
    assert_eq!(
        value_of(cx, window, "sheet-EditMessage"),
        Some(keys(&chord("EditMessage")))
    );
    query(cx, window, &kagan, "continue in a new thread");
    assert_eq!(
        value_of(cx, window, "sheet-ContinueInNewThread"),
        Some(keys(&chord("ContinueInNewThread")))
    );
}
