use std::path::Path;

use gpui::{AnyWindowHandle, Bounds, Pixels, TestAppContext, px};
use kg_domain::{
    EventKind, Link, ProjectId, Role, Thread, ThreadId, ThreadStatus, Timestamp, Visibility,
};

use super::{
    bounds_of, click, clipped_of, focused_of, label, open, press_key, scroll_transcript,
    set_preference, show_panels, shows, value_of, wait_until,
};
use crate::kagan::chat::prototype::Scripts;

const PAGE: &str = "<section><p>Hello</p></section>";

const WIDE_PAGE: &str = "<!doctype html><style>html,body{margin:0}main{display:flex;width:2600px}\
section{flex:none;width:380px}</style><main><section><p>1</p></section>\
<section><p>2</p></section><section><p>3</p></section><section><p>4</p></section>\
<section><p>5</p></section><section><p>6</p></section></main>";

fn seed_chat(data: &Path, text: &str) -> (ThreadId, usize) {
    let mut store = kg_store::Store::open(data.join("kagan.sqlite3")).expect("a store");
    let id = ThreadId("thr_proto".into());
    store
        .put_thread(&Thread {
            id: id.clone(),
            project_id: ProjectId("prj_kagan".into()),
            environment_id: None,
            title: "Prototype".into(),
            title_locked: false,
            provider: "opencode".into(),
            link: Link::Acp,
            status: ThreadStatus::Idle,
            visibility: Visibility::Visible,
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
        .expect("a thread");
    store
        .append_events(
            &id,
            Timestamp(1),
            vec![EventKind::Message {
                role: Role::Agent,
                text: text.to_owned(),
                message_id: None,
                attachments: Vec::new(),
            }],
        )
        .expect("a message");
    let offset = text.find("```prototype").expect("a fence");
    (id, offset)
}

// A thread written behind the window's back arrives with the next refresh, which marking it read
// asks for.
fn refresh(cx: &mut TestAppContext, id: &ThreadId) {
    let read = cx.update(|cx| {
        kg_core::Workspace::dispatch(
            kg_domain::Op::Thread(kg_domain::ThreadOp::SetPinned {
                id: id.clone(),
                pinned: false,
            }),
            cx,
        )
    });
    let _ = cx.foreground_executor().block_test(read);
}

fn show(
    cx: &mut TestAppContext,
    text: &str,
) -> (AnyWindowHandle, ThreadId, usize, tempfile::TempDir) {
    let (_kagan, window, data) = open(cx);
    let (id, offset) = seed_chat(data.path(), text);
    reveal(cx, window, &id);
    (window, id, offset, data)
}

fn reveal(cx: &mut TestAppContext, window: AnyWindowHandle, id: &ThreadId) {
    refresh(cx, id);
    wait_until(cx, |cx| shows(cx, window, &format!("thread-{}", id.0)));
    click(cx, window, &format!("thread-{}", id.0));
    wait_until(cx, |cx| shows(cx, window, "chat-transcript"));
}

fn name(id: &ThreadId, offset: usize, part: &str) -> String {
    let base = format!("chat-prototype-{}-1-{offset}", id.0);
    if part.is_empty() {
        base
    } else {
        format!("{base}-{part}")
    }
}

fn message_text(page: &str) -> String {
    format!("Here it is:\n\n```prototype\n{page}\n```\n")
}

fn scrolled_message_text(page: &str) -> String {
    let before = (1..=24)
        .map(|index| format!("Paragraph {index} before. {}", "word ".repeat(18)))
        .collect::<Vec<_>>()
        .join("\n\n");
    let after = (1..=24)
        .map(|index| format!("Paragraph {index} after. {}", "word ".repeat(18)))
        .collect::<Vec<_>>()
        .join("\n\n");
    format!("{before}\n\n```prototype\n{page}\n```\n\n{after}\n")
}

fn contains_bounds(outer: Bounds<Pixels>, inner: Bounds<Pixels>) -> bool {
    inner.origin.x >= outer.origin.x
        && inner.origin.y >= outer.origin.y
        && inner.right() <= outer.right()
        && inner.bottom() <= outer.bottom()
}

fn clipped_to_transcript(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    id: &ThreadId,
    offset: usize,
) -> (Bounds<Pixels>, Bounds<Pixels>) {
    let transcript = bounds_of(cx, window, "chat-transcript");
    let page_name = name(id, offset, "page");
    let page = bounds_of(cx, window, &page_name);
    let clipped = clipped_of(cx, window, &page_name);
    assert_eq!(
        clipped,
        page.intersect(&transcript),
        "the page's computed clip is its bounds inside the transcript"
    );
    assert!(
        contains_bounds(transcript, clipped),
        "the clip {clipped:?} leaves the transcript {transcript:?}"
    );
    assert!(
        !clipped.is_empty(),
        "the prototype page is visible inside the transcript"
    );
    (page, transcript)
}

fn scroll_page_top_to(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    id: &ThreadId,
    offset: usize,
    top: Pixels,
) {
    for _ in 0..20 {
        let page = bounds_of(cx, window, &name(id, offset, "page"));
        let delta = top - page.origin.y;
        if delta.as_f32().abs() <= 0.5 {
            return;
        }
        scroll_transcript(cx, window, delta.as_f32());
    }
    panic!("the prototype page did not reach {top:?}");
}

fn preview_scripts(cx: &mut TestAppContext) -> Option<Scripts> {
    cx.update(|cx| {
        cx.try_global::<crate::kagan::chat::prototype::Prototypes>()
            .and_then(|pages| pages.scripts(&crate::kagan::chat::prototype::Key::Preview))
    })
}

fn open_preview(cx: &mut TestAppContext, window: AnyWindowHandle, id: &ThreadId, offset: usize) {
    click(cx, window, &name(id, offset, "open"));
    wait_until(cx, |cx| shows(cx, window, "preview-prototype"));
}

#[gpui::test]
fn the_preview_runs_a_pages_scripts_only_after_the_persons_press(cx: &mut TestAppContext) {
    let (window, id, offset, _data) = show(cx, &message_text(PAGE));
    open_preview(cx, window, &id, offset);
    assert_eq!(label(cx, window, "preview-run-scripts"), "Run scripts");
    assert!(!shows(cx, window, "preview-runs-script"));
    assert_eq!(preview_scripts(cx), Some(Scripts::Inert));

    click(cx, window, "preview-run-scripts");
    wait_until(cx, |cx| shows(cx, window, "preview-runs-script"));
    assert_eq!(label(cx, window, "preview-runs-script"), "Runs script");
    assert!(!shows(cx, window, "preview-run-scripts"));
    assert_eq!(
        preview_scripts(cx),
        Some(Scripts::Run),
        "the page is not reloaded with its own script allowed"
    );
}

#[gpui::test]
fn a_changed_page_runs_no_script_again(cx: &mut TestAppContext) {
    let other = "<section><p>Other</p></section>";
    let text = format!("```prototype\n{PAGE}\n```\n\n```prototype\n{other}\n```\n");
    let (window, id, _offset, _data) = show(cx, &text);
    let offsets: Vec<usize> = text
        .match_indices("```prototype")
        .map(|(at, _)| at)
        .collect();
    open_preview(cx, window, &id, offsets[0]);
    click(cx, window, "preview-run-scripts");
    wait_until(cx, |cx| shows(cx, window, "preview-runs-script"));

    open_preview(cx, window, &id, offsets[1]);
    assert!(shows(cx, window, "preview-run-scripts"));
    assert!(!shows(cx, window, "preview-runs-script"));
    assert_eq!(preview_scripts(cx), Some(Scripts::Inert));
}

#[gpui::test]
fn a_thread_switch_returns_the_preview_to_inert(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let text = message_text(PAGE);
    let (first, offset) = seed_chat(data.path(), &text);
    let (second, _) = seed_chat_other(data.path(), "another thread");
    reveal(cx, window, &first);
    open_preview(cx, window, &first, offset);
    click(cx, window, "preview-run-scripts");
    wait_until(cx, |cx| shows(cx, window, "preview-runs-script"));

    reveal(cx, window, &second);
    wait_until(cx, |cx| !shows(cx, window, "preview-runs-script"));
    reveal(cx, window, &first);
    open_preview(cx, window, &first, offset);
    assert!(shows(cx, window, "preview-run-scripts"));
    assert!(!shows(cx, window, "preview-runs-script"));
    assert_eq!(preview_scripts(cx), Some(Scripts::Inert));
}

#[gpui::test]
fn a_closed_preview_tab_runs_no_script_when_it_opens_again(cx: &mut TestAppContext) {
    let (window, id, offset, _data) = show(cx, &message_text(PAGE));
    open_preview(cx, window, &id, offset);
    click(cx, window, "preview-run-scripts");
    wait_until(cx, |cx| shows(cx, window, "preview-runs-script"));

    click(cx, window, "right-tab-close-preview");
    wait_until(cx, |cx| !shows(cx, window, "preview-prototype"));
    open_preview(cx, window, &id, offset);
    assert!(shows(cx, window, "preview-run-scripts"));
    assert!(!shows(cx, window, "preview-runs-script"));
    assert_eq!(preview_scripts(cx), Some(Scripts::Inert));
}

#[gpui::test]
fn a_wide_prototype_is_clipped_to_the_chat_column(cx: &mut TestAppContext) {
    let (window, id, offset, _data) = show(cx, &message_text(WIDE_PAGE));
    cx.simulate_window_resize(window, gpui::size(px(1440.), px(900.)));
    cx.run_until_parked();
    let (page, transcript) = clipped_to_transcript(cx, window, &id, offset);
    let frame = bounds_of(cx, window, &name(&id, offset, ""));
    assert!(
        frame.origin.x >= transcript.origin.x && frame.right() <= transcript.right(),
        "the frame {frame:?} leaves the transcript {transcript:?}"
    );
    assert!(
        page.size.width < px(2600.),
        "the 2600 px page widens its prototype frame"
    );
    assert!(page.right() <= transcript.right());
}

#[gpui::test]
fn a_scrolled_prototype_is_clipped_at_the_transcript_edges(cx: &mut TestAppContext) {
    let (window, id, offset, _data) = show(cx, &scrolled_message_text(PAGE));
    cx.simulate_window_resize(window, gpui::size(px(1440.), px(900.)));
    cx.run_until_parked();
    let transcript = bounds_of(cx, window, "chat-transcript");

    scroll_page_top_to(cx, window, &id, offset, transcript.origin.y - px(80.));
    let (page, transcript) = clipped_to_transcript(cx, window, &id, offset);
    let clipped = clipped_of(cx, window, &name(&id, offset, "page"));
    assert!(page.origin.y < transcript.origin.y);
    assert_eq!(
        clipped.origin.y, transcript.origin.y,
        "the top clip cuts the scrolled page at the transcript"
    );
    assert!(clipped.size.height < page.size.height);

    scroll_page_top_to(cx, window, &id, offset, transcript.bottom() - px(260.));
    let (page, transcript) = clipped_to_transcript(cx, window, &id, offset);
    let clipped = clipped_of(cx, window, &name(&id, offset, "page"));
    assert!(page.bottom() > transcript.bottom());
    assert_eq!(
        clipped.bottom(),
        transcript.bottom(),
        "the bottom clip cuts the scrolled page at the transcript"
    );
    assert!(clipped.size.height < page.size.height);
}

#[gpui::test]
fn opening_the_right_panel_keeps_the_prototype_clipped_to_the_column(cx: &mut TestAppContext) {
    let (window, id, offset, _data) = show(cx, &message_text(PAGE));
    cx.simulate_window_resize(window, gpui::size(px(1120.), px(800.)));
    cx.run_until_parked();
    if shows(cx, window, "right-sidebar") {
        click(cx, window, "right-sidebar-toggle");
        wait_until(cx, |cx| !shows(cx, window, "right-sidebar"));
    }
    let before = bounds_of(cx, window, "chat-transcript");
    let (before_page, _) = clipped_to_transcript(cx, window, &id, offset);

    show_panels(cx, window);
    wait_until(cx, |cx| shows(cx, window, "right-sidebar"));
    let after = bounds_of(cx, window, "chat-transcript");
    let right = bounds_of(cx, window, "right-sidebar");
    let (page, _) = clipped_to_transcript(cx, window, &id, offset);
    assert!(
        after.size.width < before.size.width,
        "the right panel did not narrow the chat column"
    );
    assert!(page.size.width < before_page.size.width);
    assert!(page.right() <= after.right());
    assert!(page.right() <= right.origin.x);
}

#[gpui::test]
fn opening_the_thread_sidebar_keeps_the_prototype_clipped_to_the_column(cx: &mut TestAppContext) {
    let (window, id, offset, _data) = show(cx, &message_text(PAGE));
    set_preference(cx, "main.left-sidebar", serde_json::json!(false));
    cx.simulate_window_resize(window, gpui::size(px(1120.), px(800.)));
    cx.run_until_parked();
    wait_until(cx, |cx| !shows(cx, window, "sidebar-pane"));
    let before = bounds_of(cx, window, "chat-transcript");

    click(cx, window, "left-sidebar-toggle");
    wait_until(cx, |cx| shows(cx, window, "sidebar-pane"));
    let after = bounds_of(cx, window, "chat-transcript");
    let (page, _) = clipped_to_transcript(cx, window, &id, offset);
    assert!(after.origin.x > before.origin.x);
    assert!(after.size.width < before.size.width);
    assert!(page.size.width <= after.size.width);
    assert!(page.origin.x >= after.origin.x);
    assert!(page.right() <= after.right());
}

#[gpui::test]
fn the_frame_is_the_message_width_and_holds_the_page(cx: &mut TestAppContext) {
    let (window, id, offset, _data) = show(cx, &message_text(PAGE));
    let frame = name(&id, offset, "");
    assert!(shows(cx, window, &frame));
    assert_eq!(label(cx, window, &frame), "Prototype");
    assert_eq!(
        value_of(cx, window, &frame),
        Some(format!("{} bytes", PAGE.len()))
    );
    assert_eq!(
        bounds_of(cx, window, &name(&id, offset, "page"))
            .size
            .height,
        px(360.)
    );
    assert!(
        bounds_of(cx, window, &name(&id, offset, "page")).size.width > px(0.),
        "the page has the row's width"
    );
    assert_eq!(
        bounds_of(cx, window, &frame).size.width,
        bounds_of(cx, window, "chat-message-1").size.width,
        "the frame takes the message's width"
    );
    assert_eq!(
        label(cx, window, &name(&id, offset, "open")),
        "Open in Preview"
    );
    assert_eq!(
        label(cx, window, &name(&id, offset, "reveal")),
        "Show source"
    );
}

#[gpui::test]
fn open_in_preview_shows_the_same_page_in_the_tab(cx: &mut TestAppContext) {
    let (window, id, offset, _data) = show(cx, &message_text(PAGE));
    click(cx, window, &name(&id, offset, "open"));
    wait_until(cx, |cx| shows(cx, window, "preview-prototype"));
    assert!(shows(cx, window, "right-tab-preview"));
    assert_eq!(
        value_of(cx, window, "preview-prototype"),
        Some(format!("{} bytes", PAGE.len()))
    );
    let panel = bounds_of(cx, window, "preview");
    let header = bounds_of(cx, window, "preview-header");
    assert_eq!(
        bounds_of(cx, window, "preview-prototype").size.height,
        panel.size.height - header.size.height,
        "the page fills the tab under its header"
    );
}

#[gpui::test]
fn show_source_reveals_the_fence_text(cx: &mut TestAppContext) {
    let (window, id, offset, _data) = show(cx, &message_text(PAGE));
    let text = name(&id, offset, "text");
    assert!(!shows(cx, window, &text));
    click(cx, window, &name(&id, offset, "reveal"));
    assert!(shows(cx, window, &text));
    assert_eq!(
        label(cx, window, &name(&id, offset, "reveal")),
        "Hide source"
    );
    click(cx, window, &name(&id, offset, "reveal"));
    assert!(!shows(cx, window, &text));
}

#[gpui::test]
fn a_second_prototype_in_one_message_has_its_own_frame(cx: &mut TestAppContext) {
    let text = format!("```prototype\n{PAGE}\n```\n\n```prototype\n{PAGE}\n```\n");
    let (window, id, offset, _data) = show(cx, &text);
    let mut fences = text.match_indices("```prototype").map(|(at, _)| at);
    let first_offset = fences.next().expect("the first fence");
    let second_offset = fences.next().expect("the second fence");
    assert_eq!(offset, first_offset);
    assert!(shows(cx, window, &name(&id, first_offset, "")));
    assert!(shows(cx, window, &name(&id, second_offset, "")));
}

#[gpui::test]
fn a_fourth_prototype_drops_the_first_frame(cx: &mut TestAppContext) {
    let page = "<p>x</p>";
    let mut text = String::new();
    for _ in 0..4 {
        text.push_str("```prototype\n");
        text.push_str(page);
        text.push_str("\n```\n\n");
    }
    let (_window, id, first, _data) = show(cx, &text);
    let keys = cx
        .update(|cx| {
            cx.try_global::<crate::kagan::chat::prototype::Prototypes>()
                .map(crate::kagan::chat::prototype::Prototypes::frames)
        })
        .expect("the window holds its frames");
    assert_eq!(keys.len(), 3, "three warm frames, not four");
    let offsets: Vec<usize> = keys
        .iter()
        .filter_map(|key| match key {
            crate::kagan::chat::prototype::Key::Message { offset, .. } => Some(*offset),
            crate::kagan::chat::prototype::Key::Preview => None,
        })
        .collect();
    assert!(!offsets.contains(&first), "the first frame went");
    assert_eq!(offsets.len(), 3);
    let _ = id;
}

#[gpui::test]
fn a_reopened_thread_draws_its_prototype_again(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let text = message_text(PAGE);
    let (first, offset) = seed_chat(data.path(), &text);
    let (second, _) = seed_chat_other(data.path(), "another thread");
    reveal(cx, window, &first);
    assert!(shows(cx, window, &name(&first, offset, "")));
    reveal(cx, window, &second);
    wait_until(cx, |cx| !shows(cx, window, &name(&first, offset, "")));
    click(cx, window, &format!("thread-{}", first.0));
    wait_until(cx, |cx| shows(cx, window, &name(&first, offset, "")));
}

fn seed_chat_other(data: &Path, text: &str) -> (ThreadId, usize) {
    let mut store = kg_store::Store::open(data.join("kagan.sqlite3")).expect("a store");
    let id = ThreadId("thr_other".into());
    let mut thread = store
        .thread(&ThreadId("thr_proto".into()))
        .expect("a read")
        .expect("the seeded chat");
    thread.id = id.clone();
    store.put_thread(&thread).expect("a thread");
    store
        .append_events(
            &id,
            Timestamp(2),
            vec![EventKind::Message {
                role: Role::Agent,
                text: text.to_owned(),
                message_id: None,
                attachments: Vec::new(),
            }],
        )
        .expect("a message");
    (id, 0)
}

#[gpui::test]
fn the_frame_fits_the_narrowest_center(cx: &mut TestAppContext) {
    let (window, id, offset, _data) = show(cx, &message_text(PAGE));
    set_preference(cx, "main.left-sidebar", serde_json::json!(false));
    cx.simulate_window_resize(window, gpui::size(px(528.), px(600.)));
    cx.run_until_parked();
    let center = bounds_of(cx, window, "center");
    let frame = bounds_of(cx, window, &name(&id, offset, ""));
    assert!(frame.size.width <= center.size.width);
    assert!(frame.size.width > px(0.));
    assert_eq!(
        bounds_of(cx, window, &name(&id, offset, "page"))
            .size
            .height,
        px(360.)
    );
}

#[gpui::test]
fn the_keyboard_reaches_the_frame_and_enter_reveals_the_source(cx: &mut TestAppContext) {
    let (window, id, offset, _data) = show(cx, &message_text(PAGE));
    let reveal = name(&id, offset, "reveal");
    let mut open_seen = false;
    let mut reveal_seen = false;
    for _ in 0..120 {
        press_key(cx, window, "tab");
        if focused_of(cx, window, &name(&id, offset, "open")) == Some(true) {
            open_seen = true;
        }
        if focused_of(cx, window, &reveal) == Some(true) {
            reveal_seen = true;
            break;
        }
    }
    assert!(open_seen, "Tab reaches Open in Preview");
    assert!(reveal_seen, "Tab reaches Show source");
    press_key(cx, window, "enter");
    assert!(shows(cx, window, &name(&id, offset, "text")));
}

#[gpui::test]
fn enter_on_open_shows_the_page_in_preview(cx: &mut TestAppContext) {
    let (window, id, offset, _data) = show(cx, &message_text(PAGE));
    let open = name(&id, offset, "open");
    let mut focused = false;
    for _ in 0..120 {
        press_key(cx, window, "tab");
        if focused_of(cx, window, &open) == Some(true) {
            focused = true;
            break;
        }
    }
    assert!(focused, "Tab reaches Open in Preview");
    press_key(cx, window, "enter");
    wait_until(cx, |cx| shows(cx, window, "preview-prototype"));
}
