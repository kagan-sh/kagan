use std::time::Duration;

use gpui::{
    AnyWindowHandle, AppContext as _, ClipboardItem, ElementId, Entity, ExternalPaths,
    FileDropEvent, Focusable as _, Image, ImageFormat, InputEvent as _, Modifiers, TestAppContext,
    point, px,
};
use gpui_kit::base::TextSelection;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::input::Undo;
use kg_core::Workspace;
use kg_domain::{
    ApprovalDetail, Attachment, Conversation, Event, EventKind, Forks, InteractionOption, Link, Op,
    OptionRole, PendingInteraction, PendingInteractionId, Role, Thread, ThreadCommand, ThreadId,
    ThreadOp, ThreadOption, ThreadOptionValue, ThreadStatus, Timestamp, ToolCall, ToolKind,
    ToolStatus, UiOp,
};
#[cfg(unix)]
use kg_domain::{EnvironmentSpec, OpResult, Run};

#[cfg(unix)]
use super::role_of;
use super::{
    bounds_of, chord, click, click_through_driver, disabled, drag_to, filled_with, focused_name,
    focused_of, git, hint_of, hover_to, label, open, open_then, painted, pending, point_at, press,
    press_key, release, right_click, ringed_box, ringed_with, row_top, run_shell, selected_of,
    set_preference, show_panels, shown, shows, shows_within, thread_record, value_of, visible_of,
    wait_until,
};
use crate::kagan::{ContinueInNewThread, EditMessage};
use crate::tests::sidebar::layout::span;

fn seed_thread(data: &std::path::Path, events: Vec<EventKind>) -> ThreadId {
    seed_thread_in(data, None, events)
}

fn seed_thread_in(
    data: &std::path::Path,
    environment: Option<kg_domain::EnvironmentId>,
    events: Vec<EventKind>,
) -> ThreadId {
    let mut store = kg_store::Store::open(data.join("kagan.sqlite3")).unwrap();
    if let Some(environment) = &environment {
        store
            .put_environment(&kg_domain::Environment {
                id: environment.clone(),
                project_id: kg_domain::ProjectId("prj_kagan".into()),
                path: data.join("worktree"),
                status: kg_domain::EnvironmentStatus::Ready,
                provider: kg_domain::EnvironmentProvider::Worktree,
                branch: None,
                base_branch: None,
                retire_at: None,
                error: None,
            })
            .unwrap();
    }
    let id = ThreadId("thr_chat".into());
    store
        .put_thread(&Thread {
            id: id.clone(),
            project_id: kg_domain::ProjectId("prj_kagan".into()),
            environment_id: environment,
            title: "Chat".into(),
            title_locked: false,
            provider: "opencode".into(),
            link: Link::Acp,
            status: ThreadStatus::Idle,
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
    store.append_events(&id, Timestamp(1), events).unwrap();
    id
}

fn seed_acp_thread(data: &std::path::Path) -> ThreadId {
    seed_thread(data, Vec::new())
}

// The seeded chat under another id, so a test can show two threads in turn.
fn seed_sibling(data: &std::path::Path, id: &str) -> ThreadId {
    let store = kg_store::Store::open(data.join("kagan.sqlite3")).unwrap();
    let mut thread = store
        .thread(&ThreadId("thr_chat".into()))
        .unwrap()
        .expect("the seeded chat");
    thread.id = ThreadId(id.into());
    store.put_thread(&thread).unwrap();
    thread.id
}

fn show_chat_with(
    cx: &mut TestAppContext,
    events: Vec<EventKind>,
) -> (
    Entity<crate::kagan::Kagan>,
    AnyWindowHandle,
    tempfile::TempDir,
) {
    show_chat_from(cx, events, |_| {})
}

// The chat with a library's keys bound before the window's, as the kit binds its own.
pub(super) fn show_chat_then(
    cx: &mut TestAppContext,
    keys: impl FnOnce(&mut gpui::App),
) -> (
    Entity<crate::kagan::Kagan>,
    AnyWindowHandle,
    tempfile::TempDir,
) {
    show_chat_from(cx, chat_messages(), keys)
}

fn show_chat_from(
    cx: &mut TestAppContext,
    events: Vec<EventKind>,
    keys: impl FnOnce(&mut gpui::App),
) -> (
    Entity<crate::kagan::Kagan>,
    AnyWindowHandle,
    tempfile::TempDir,
) {
    let (kagan, window, data) = open_then(cx, keys);
    let id = seed_thread(data.path(), events);
    reveal(cx, window, &id);
    (kagan, window, data)
}

fn reveal(cx: &mut TestAppContext, window: AnyWindowHandle, id: &ThreadId) {
    refresh(cx, id);
    wait_until(cx, |cx| shows(cx, window, &format!("thread-{}", id.0)));
    click(cx, window, &format!("thread-{}", id.0));
    wait_until(cx, |cx| shows(cx, window, "chat-transcript"));
}

// The meridian only fits beside the centered column on a wide pane, so its tests open there.
fn show_meridian_chat_with(
    cx: &mut TestAppContext,
    events: Vec<EventKind>,
) -> (
    Entity<crate::kagan::Kagan>,
    AnyWindowHandle,
    tempfile::TempDir,
) {
    let shown = show_chat_with(cx, events);
    cx.simulate_window_resize(shown.1, gpui::size(gpui::px(1400.), gpui::px(900.)));
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, shown.1, "chat-meridian"));
    shown
}

#[gpui::test]
fn a_plugin_first_message_waits_in_the_chat_box(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let id = seed_acp_thread(data.path());
    cx.update(|cx| {
        crate::kagan::chat::seed(
            &id,
            "Build a kagan plugin that does this: adds a hello button.".into(),
            cx,
        );
    });
    reveal(cx, window, &id);
    assert_eq!(
        crate::tests::kagan::value_of(cx, window, "chat-prompt"),
        Some("Build a kagan plugin that does this: adds a hello button.".to_owned())
    );
    let _ = kagan;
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

fn seed_child(
    data: &std::path::Path,
    parent: &ThreadId,
    id: &str,
    title: &str,
    status: ThreadStatus,
) -> ThreadId {
    let store = kg_store::Store::open(data.join("kagan.sqlite3")).unwrap();
    let id = ThreadId(id.into());
    store
        .put_thread(&Thread {
            id: id.clone(),
            project_id: kg_domain::ProjectId("prj_kagan".into()),
            environment_id: None,
            title: title.into(),
            title_locked: false,
            provider: "opencode".into(),
            link: Link::Acp,
            status,
            visibility: kg_domain::Visibility::Visible,
            parent_thread_id: Some(parent.clone()),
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

fn mode(current: &str, values: &[(&str, &str)]) -> EventKind {
    EventKind::Options {
        options: vec![ThreadOption {
            id: "mode".into(),
            name: "Mode".into(),
            category: Some(kg_domain::MODE_CATEGORY.into()),
            description: None,
            value: current.into(),
            values: values
                .iter()
                .map(|(value, name)| ThreadOptionValue {
                    value: (*value).into(),
                    name: (*name).into(),
                    description: Some(format!("{name} does things")),
                })
                .collect(),
        }],
    }
}

fn model(current: &str, values: &[(&str, &str)]) -> EventKind {
    EventKind::Options {
        options: vec![ThreadOption {
            id: "model".into(),
            name: "Model".into(),
            category: Some("model".into()),
            description: None,
            value: current.into(),
            values: values
                .iter()
                .map(|(value, name)| ThreadOptionValue {
                    value: (*value).into(),
                    name: (*name).into(),
                    description: None,
                })
                .collect(),
        }],
    }
}

// A group long enough to search, with the description the agent puts under each name.
fn described_model(current: &str, values: &[(&str, &str, &str)]) -> EventKind {
    EventKind::Options {
        options: vec![ThreadOption {
            id: "model".into(),
            name: "Model".into(),
            category: Some("model".into()),
            description: None,
            value: current.into(),
            values: values
                .iter()
                .map(|(value, name, description)| ThreadOptionValue {
                    value: (*value).into(),
                    name: (*name).into(),
                    description: Some((*description).into()),
                })
                .collect(),
        }],
    }
}

// Eight or more values open the searchable overlay instead of a menu.
const SEARCHABLE_MODELS: &[(&str, &str, &str)] = &[
    ("default", "Default (recommended)", "Opus 5.5"),
    ("opus", "Opus 5.5", "For complex work and everyday tasks"),
    ("fable", "Fable 5.2", "For your toughest challenges"),
    ("sonnet", "Sonnet 5.5", "A quick answer for small edits"),
    ("haiku", "Haiku 5.5", "The fastest of them all"),
    ("deepseek", "DeepSeek V4.1 Flash", "Cheap and steady"),
    (
        "gemini",
        "Gemini 3.8 Flash",
        "A wide context for long files",
    ),
    ("flint", "Flint 40B Free", "Runs without a plan"),
];

fn effort(current: &str, values: &[(&str, &str)]) -> EventKind {
    EventKind::Options {
        options: vec![ThreadOption {
            id: "thought_level".into(),
            name: "Effort".into(),
            category: Some("thought_level".into()),
            description: None,
            value: current.into(),
            values: values
                .iter()
                .map(|(value, name)| ThreadOptionValue {
                    value: (*value).into(),
                    name: (*name).into(),
                    description: None,
                })
                .collect(),
        }],
    }
}

// Any group the agent names, such as `fast_mode`, with its values and no description.
fn group(id: &str, name: &str, current: &str, values: &[(&str, &str)]) -> EventKind {
    EventKind::Options {
        options: vec![ThreadOption {
            id: id.into(),
            name: name.into(),
            category: None,
            description: None,
            value: current.into(),
            values: values
                .iter()
                .map(|(value, name)| ThreadOptionValue {
                    value: (*value).into(),
                    name: (*name).into(),
                    description: None,
                })
                .collect(),
        }],
    }
}

// One answer carries every option the agent offered, so two helpers become one event.
fn offers(events: Vec<EventKind>) -> EventKind {
    let mut offered = Vec::new();
    for event in events {
        if let EventKind::Options { options } = event {
            offered.extend(options);
        }
    }
    EventKind::Options { options: offered }
}

fn seed_running_thread(data: &std::path::Path, events: Vec<EventKind>) -> ThreadId {
    let id = seed_thread(data, events);
    let store = kg_store::Store::open(data.join("kagan.sqlite3")).unwrap();
    store
        .set_thread_status(&id, ThreadStatus::Active, Timestamp(2))
        .unwrap();
    id
}

fn show_running_chat(
    cx: &mut TestAppContext,
    events: Vec<EventKind>,
) -> (
    Entity<crate::kagan::Kagan>,
    AnyWindowHandle,
    tempfile::TempDir,
) {
    let (kagan, window, data) = open(cx);
    let id = seed_running_thread(data.path(), events);
    reveal(cx, window, &id);
    (kagan, window, data)
}

fn show_busy_chat(
    cx: &mut TestAppContext,
    events: Vec<EventKind>,
) -> (
    Entity<crate::kagan::Kagan>,
    AnyWindowHandle,
    tempfile::TempDir,
) {
    let shown = show_running_chat(cx, events);
    answering(&ThreadId("thr_chat".into()), cx);
    shown
}

fn show_chat(
    cx: &mut TestAppContext,
) -> (
    Entity<crate::kagan::Kagan>,
    AnyWindowHandle,
    tempfile::TempDir,
) {
    show_chat_with(cx, chat_messages())
}

fn chat_messages() -> Vec<EventKind> {
    vec![
        EventKind::Message {
            role: Role::User,
            text: "say hi".into(),
            message_id: None,
            attachments: Vec::new(),
        },
        EventKind::Message {
            role: Role::Agent,
            text: "hi there".into(),
            message_id: None,
            attachments: Vec::new(),
        },
    ]
}

fn tool(
    id: &str,
    kind: ToolKind,
    status: ToolStatus,
    title: &str,
    input: Option<serde_json::Value>,
    output: Option<&str>,
) -> EventKind {
    EventKind::Tool(ToolCall {
        id: id.into(),
        name: None,
        kind: Some(kind),
        title: Some(title.into()),
        status: Some(status),
        input,
        output: output.map(str::to_owned),
        diff: Vec::new(),
        locations: Vec::new(),
        approval: None,
    })
}

fn message(message_id: &str, text: &str) -> EventKind {
    EventKind::Message {
        role: Role::Agent,
        text: text.into(),
        message_id: Some(message_id.into()),
        attachments: Vec::new(),
    }
}

// One prompt and its answer per turn, so the person's and the agent's rows alternate.
fn turns(count: usize) -> Vec<EventKind> {
    (0..count)
        .flat_map(|turn| {
            [
                EventKind::Message {
                    role: Role::User,
                    text: format!("question {turn}"),
                    message_id: Some(format!("q{turn}")),
                    attachments: Vec::new(),
                },
                message(&format!("a{turn}"), &format!("answer {turn}")),
            ]
        })
        .collect()
}

#[gpui::test]
fn the_composer_keeps_attach_until_the_box_is_reached(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat(cx);
    // A chat opens with the box focused, so the box's own chrome is there from the start.
    assert_eq!(
        value_of(cx, window, "chat-controls").as_deref(),
        Some("shown")
    );
    click(cx, window, "chat-transcript");
    assert!(
        !shows(cx, window, "chat-controls"),
        "the composer draws attach and the model after someone reaches for the box"
    );
    assert_eq!(
        value_of(cx, window, "chat-controls").as_deref(),
        Some("hidden"),
        "the composer draws attach and the model after someone reaches for the box"
    );
    click(cx, window, "chat-prompt");
    assert!(
        shows(cx, window, "chat-controls"),
        "focusing the box does not bring its controls"
    );
}

#[gpui::test]
fn the_page_header_shows_its_controls_at_rest(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    // The pointer stayed on the row: the header still names its doors, so a person who never
    // reaches for the top right knows it is there.
    assert!(
        shows(cx, window, "header-actions"),
        "the header paints its actions at rest"
    );
    for control in ["thread-actions-trigger", "right-sidebar-toggle"] {
        assert_eq!(
            visible_of(cx, window, control),
            Some(true),
            "{control} waits for the pointer"
        );
    }
}

#[gpui::test]
fn pointing_at_the_header_moves_none_of_its_controls(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    let place = |cx: &mut TestAppContext, window| {
        ["thread-actions-trigger", "right-sidebar-toggle"].map(|control| {
            let bounds = bounds_of(cx, window, control);
            (
                bounds.origin.x.as_f32(),
                bounds.origin.y.as_f32(),
                bounds.size.width.as_f32(),
                bounds.size.height.as_f32(),
            )
        })
    };
    let before = place(cx, window);
    point_at(cx, window, "page-header");
    assert_eq!(
        place(cx, window),
        before,
        "the pointer entering the header moved one of its controls"
    );
}

#[gpui::test]
fn f6_lands_on_the_page_header_in_a_terminal_thread(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    let row = format!("thread-{}", id.0);
    wait_until(cx, |cx| shows(cx, window, &row));
    click(cx, window, &row);
    wait_until(cx, |cx| shows(cx, window, "terminal"));
    press_key(cx, window, "f6");
    assert_eq!(
        focused_of(cx, window, "thread-actions-trigger"),
        Some(true),
        "F6 from the terminal did not land on the thread menu"
    );
}

#[gpui::test]
fn an_acp_thread_shows_its_transcript_and_prompt_box(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat(cx);
    assert!(!shows(cx, window, "terminal"));
    wait_until(cx, |cx| {
        value_of(cx, window, "chat-message-2").is_some_and(|text| text.contains("hi there"))
    });
    assert_eq!(
        value_of(cx, window, "chat-message-1").as_deref(),
        Some("say hi")
    );
    assert!(shows(cx, window, "chat-prompt"));
    assert!(shows(cx, window, "chat-box"));
    // A stopped agent offers the way on where Send would be, and says why in one line.
    assert!(shows(cx, window, "chat-start-again"));
    assert!(!shows(cx, window, "chat-send"));
    assert_eq!(
        hint_of(cx, window, "chat-prompt").as_deref(),
        Some("OpenCode is not running. Start it again to send."),
        "an empty stopped box says how it ended where the draft would be"
    );
    assert!(
        !shows(cx, window, "chat-note"),
        "the line shows only when a draft hides the hint"
    );
    assert!(!shows(cx, window, "ended"), "no second bar under the box");
}

#[gpui::test]
fn a_work_row_expands_and_collapses(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat_with(
        cx,
        vec![tool(
            "t1",
            ToolKind::Read,
            ToolStatus::Completed,
            "Read file auth.spec.ts",
            Some(serde_json::json!({"file_path": "auth.spec.ts"})),
            Some("one\ntwo"),
        )],
    );
    wait_until(cx, |cx| {
        value_of(cx, window, "chat-work-1").is_some_and(|value| value.contains("collapsed"))
    });
    assert_eq!(
        value_of(cx, window, "chat-work-1").as_deref(),
        Some("collapsed · done")
    );
    assert!(!shows(cx, window, "chat-work-body-1"));
    click(cx, window, "chat-work-1");
    wait_until(cx, |cx| shows(cx, window, "chat-work-body-1"));
    assert_eq!(
        value_of(cx, window, "chat-work-1").as_deref(),
        Some("expanded · done")
    );
    click(cx, window, "chat-work-1");
    wait_until(cx, |cx| !shows(cx, window, "chat-work-body-1"));
    // Enter does what the click did, once the row has focus.
    for _ in 0..40 {
        cx.simulate_keystrokes(window, "tab");
        cx.run_until_parked();
        if focused_of(cx, window, "chat-work-1") != Some(true) {
            continue;
        }
        cx.simulate_keystrokes(window, "enter");
        cx.run_until_parked();
        break;
    }
    wait_until(cx, |cx| shows(cx, window, "chat-work-body-1"));
}

#[gpui::test]
fn two_open_rows_keep_their_own_bodies(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat_with(
        cx,
        vec![
            tool(
                "t1",
                ToolKind::Execute,
                ToolStatus::Completed,
                "Ran one",
                Some(serde_json::json!({"command": "one"})),
                Some("one"),
            ),
            tool(
                "t2",
                ToolKind::Execute,
                ToolStatus::Completed,
                "Ran two",
                Some(serde_json::json!({"command": "two"})),
                Some("two"),
            ),
        ],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-work-1"));
    click(cx, window, "chat-work-1");
    wait_until(cx, |cx| shows(cx, window, "chat-terminal-1"));
    click(cx, window, "chat-work-2");
    wait_until(cx, |cx| shows(cx, window, "chat-terminal-2"));
    assert!(shows(cx, window, "chat-terminal-1"), "the first body stays");
}

// A light theme's terminal ground is the page's own fill, so a chat's command-output block takes
// the page's hairline and still reads as one block; a dark theme's own fill needs no edge.
#[gpui::test]
fn a_light_chat_output_block_keeps_the_page_hairline(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat_with(
        cx,
        vec![tool(
            "t1",
            ToolKind::Execute,
            ToolStatus::Completed,
            "Ran command",
            Some(serde_json::json!({"command": "ls"})),
            Some("line one\nline two"),
        )],
    );
    cx.update(|cx| {
        Workspace::dispatch(
            Op::Theme(kg_domain::ThemeOp::Set {
                theme: "night".into(),
                mode: kg_domain::Appearance::Light,
            }),
            cx,
        )
        .detach();
    });
    wait_until(cx, |cx| shows(cx, window, "chat-work-1"));
    click(cx, window, "chat-work-1");
    wait_until(cx, |cx| shows(cx, window, "chat-terminal-1"));
    let line = cx.update(|cx| cx.theme().border);
    wait_until(cx, |cx| ringed_with(cx, window, "chat-terminal-1", line));
}

// A chat's command-output block selects in the terminal's own foreground wash, not the accent.
#[gpui::test]
fn a_chat_output_block_selects_in_the_terminal_wash(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat_with(
        cx,
        vec![tool(
            "t1",
            ToolKind::Execute,
            ToolStatus::Completed,
            "Ran command",
            Some(serde_json::json!({"command": "ls"})),
            Some("line one\nline two"),
        )],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-work-1"));
    click(cx, window, "chat-work-1");
    wait_until(cx, |cx| shows(cx, window, "chat-terminal-1"));
    let wash = cx.update(|cx| crate::theme::terminal_selection(cx));
    let block = bounds_of(cx, window, "chat-terminal-1");
    let (start, end) = (
        point(block.origin.x + px(12.), block.origin.y + px(8.)),
        point(block.right() - px(12.), block.bottom() - px(6.)),
    );
    press(cx, window, start, 1, Modifiers::default());
    drag_to(cx, window, end);
    assert!(
        filled_with(cx, window, "chat-terminal-1", wash),
        "the block did not select in the terminal's own wash"
    );
    release(cx, window, end, 1, Modifiers::default());
}

#[gpui::test]
fn a_failed_command_row_reads_failed(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat_with(
        cx,
        vec![tool(
            "t1",
            ToolKind::Execute,
            ToolStatus::Failed,
            "Run the tests",
            Some(serde_json::json!({"command": "cargo t"})),
            Some("one failure"),
        )],
    );
    wait_until(cx, |cx| {
        value_of(cx, window, "chat-work-1").is_some_and(|value| value.contains("failed"))
    });
    assert_eq!(
        value_of(cx, window, "chat-work-1").as_deref(),
        Some("collapsed · failed")
    );
    let name = super::label(cx, window, "chat-work-1");
    assert!(name.contains("Ran command"), "{name}");
    assert!(
        name.ends_with("failed"),
        "the row says the word too: {name}"
    );
}

#[gpui::test]
fn a_running_command_previews_its_output(cx: &mut TestAppContext) {
    let lines: Vec<String> = (1..=60).map(|n| format!("line {n}")).collect();
    let output = lines.join("\n");
    let (_kagan, window, _data) = show_running_chat(
        cx,
        vec![tool(
            "t1",
            ToolKind::Execute,
            ToolStatus::InProgress,
            "Run the tests",
            Some(serde_json::json!({"command": "cargo t"})),
            Some(&output),
        )],
    );
    wait_until(cx, |cx| {
        shows(cx, window, "chat-preview-1")
            && value_of(cx, window, "chat-preview-1").is_some_and(|text| text.contains("line 60"))
    });
    let preview = value_of(cx, window, "chat-preview-1").expect("a preview");
    assert_eq!(preview.lines().count(), 3, "{preview}");
    click(cx, window, "chat-work-1");
    wait_until(cx, |cx| shows(cx, window, "chat-terminal-1"));
    let body = value_of(cx, window, "chat-terminal-1").expect("a body");
    assert!(body.contains("line 60"), "the newest line is in the body");
    assert!(!body.contains("line 1\n"), "the first lines scrolled away");
}

#[gpui::test]
fn a_failure_that_ends_the_turn_reads_expanded(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat_with(
        cx,
        vec![
            EventKind::TurnStarted,
            tool(
                "t1",
                ToolKind::Execute,
                ToolStatus::Failed,
                "Run the tests",
                Some(serde_json::json!({"command": "cargo t"})),
                Some("one failure"),
            ),
            EventKind::TurnEnded {
                outcome: kg_domain::TurnOutcome::Failed,
                error: None,
            },
        ],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-turn-2"));
    assert_eq!(
        label(cx, window, "chat-turn-2"),
        "Worked for 1 s · failed",
        "the failed turn says why it stays open"
    );
    assert_eq!(
        value_of(cx, window, "chat-turn-2").as_deref(),
        Some("expanded · failed"),
        "the fold row says the failed word once"
    );
    wait_until(cx, |cx| {
        value_of(cx, window, "chat-work-2").as_deref() == Some("expanded · failed")
    });
    assert!(shows(cx, window, "chat-work-body-2"));
}

#[gpui::test]
fn an_old_failed_turn_folds_once_the_next_one_ends(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat_with(
        cx,
        vec![
            EventKind::TurnStarted,
            tool(
                "t1",
                ToolKind::Execute,
                ToolStatus::Failed,
                "Run the tests",
                Some(serde_json::json!({"command": "cargo t"})),
                Some("one failure"),
            ),
            EventKind::TurnEnded {
                outcome: kg_domain::TurnOutcome::Failed,
                error: None,
            },
            EventKind::TurnStarted,
            tool(
                "t2",
                ToolKind::Read,
                ToolStatus::Completed,
                "Read file",
                Some(serde_json::json!({"file_path": "a.ts"})),
                Some("one line"),
            ),
            EventKind::Message {
                role: Role::Agent,
                text: "Done.".into(),
                message_id: None,
                attachments: Vec::new(),
            },
            EventKind::TurnEnded {
                outcome: kg_domain::TurnOutcome::Completed,
                error: None,
            },
        ],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-turn-5"));
    assert_eq!(
        value_of(cx, window, "chat-turn-2").as_deref(),
        Some("collapsed · failed"),
        "a failure folds once a later turn is the last row"
    );
    assert_eq!(
        value_of(cx, window, "chat-turn-5").as_deref(),
        Some("collapsed · done")
    );
}

#[gpui::test]
fn looking_work_folds_into_one_bundle(cx: &mut TestAppContext) {
    let mut events = Vec::new();
    for (id, path) in [("t1", "a.ts"), ("t2", "b.ts"), ("t3", "c.ts")] {
        events.push(tool(
            id,
            ToolKind::Read,
            ToolStatus::Completed,
            "Read file",
            Some(serde_json::json!({"file_path": path})),
            Some("one line"),
        ));
    }
    events.push(tool(
        "t4",
        ToolKind::Edit,
        ToolStatus::Completed,
        "Edited file",
        Some(serde_json::json!({"file_path": "a.ts"})),
        None,
    ));
    let (_kagan, window, _data) = show_chat_with(cx, events);
    wait_until(cx, |cx| shows(cx, window, "chat-bundle-1"));
    assert_eq!(
        super::label(cx, window, "chat-bundle-1"),
        "Explored 3 files"
    );
    assert!(shows(cx, window, "chat-work-4"), "the edit is its own row");
    assert!(!shows(cx, window, "chat-work-1"), "a bundle hides its rows");
    click(cx, window, "chat-bundle-1");
    for id in 1..=3 {
        let row = format!("chat-work-{id}");
        wait_until(cx, |cx| shows(cx, window, &row));
    }
    // A member opens on its own, and the bundle stays open around it.
    click(cx, window, "chat-work-1");
    wait_until(cx, |cx| shows(cx, window, "chat-output-1"));
    assert_eq!(
        value_of(cx, window, "chat-work-1").as_deref(),
        Some("expanded · done")
    );
    assert_eq!(
        value_of(cx, window, "chat-bundle-1").as_deref(),
        Some("expanded · done")
    );
}

#[gpui::test]
fn a_turn_that_ends_hides_its_work_until_the_person_opens_it(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat_with(
        cx,
        vec![
            EventKind::TurnStarted,
            tool(
                "t1",
                ToolKind::Read,
                ToolStatus::Completed,
                "Read file",
                Some(serde_json::json!({"file_path": "a.ts"})),
                Some("one line"),
            ),
            tool(
                "t2",
                ToolKind::Read,
                ToolStatus::Completed,
                "Read file",
                Some(serde_json::json!({"file_path": "b.ts"})),
                Some("one line"),
            ),
            EventKind::TurnEnded {
                outcome: kg_domain::TurnOutcome::Completed,
                error: None,
            },
        ],
    );
    // The turn started at seq 1, the first read at 2, and it ended at 4.
    wait_until(cx, |cx| shows(cx, window, "chat-turn-2"));
    assert_eq!(
        value_of(cx, window, "chat-turn-2").as_deref(),
        Some("collapsed · done")
    );
    assert!(
        !shows(cx, window, "chat-bundle-2"),
        "the finished turn's steps stay hidden"
    );
    click(cx, window, "chat-turn-2");
    wait_until(cx, |cx| shows(cx, window, "chat-bundle-2"));
    assert_eq!(
        label(cx, window, "chat-bundle-2"),
        "Explored 2 files",
        "the two reads are one step of the group"
    );
}

#[gpui::test]
fn a_finished_turn_folds_its_work_and_keeps_the_answer(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat_with(
        cx,
        vec![
            EventKind::Message {
                role: Role::User,
                text: "find the flaky test".into(),
                message_id: None,
                attachments: Vec::new(),
            },
            EventKind::TurnStarted,
            tool(
                "t1",
                ToolKind::Read,
                ToolStatus::Completed,
                "Read file",
                Some(serde_json::json!({"file_path": "auth.spec.ts"})),
                Some("one line"),
            ),
            EventKind::Message {
                role: Role::Agent,
                text: "Found it.".into(),
                message_id: None,
                attachments: Vec::new(),
            },
            EventKind::TurnEnded {
                outcome: kg_domain::TurnOutcome::Completed,
                error: None,
            },
        ],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-turn-3"));
    assert_eq!(label(cx, window, "chat-turn-3"), "Worked for 1 s · 1 step");
    assert_eq!(
        value_of(cx, window, "chat-turn-3").as_deref(),
        Some("collapsed · done")
    );
    assert!(!shows(cx, window, "chat-work-3"), "the work folds away");
    assert!(
        value_of(cx, window, "chat-message-4").is_some_and(|text| text.contains("Found it.")),
        "the answer stays in view"
    );
    click(cx, window, "chat-turn-3");
    wait_until(cx, |cx| shows(cx, window, "chat-work-3"));
}

#[gpui::test]
fn a_messages_time_and_copy_wait_for_the_pointer(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat(cx);
    wait_until(cx, |cx| {
        value_of(cx, window, "chat-message-2").is_some_and(|text| text.contains("hi there"))
    });
    assert!(
        !shows(cx, window, "chat-copy-1"),
        "a person's Copy waits for the pointer"
    );
    assert!(
        !shows(cx, window, "chat-copy-2"),
        "an agent's Copy waits for the pointer"
    );
    crate::tests::sidebar::layout::hover_row(cx, window, "chat-message-1");
    wait_until(cx, |cx| shows(cx, window, "chat-copy-1"));
    assert!(
        !shows(cx, window, "chat-copy-2"),
        "only the message under the pointer shows its actions"
    );
}

#[gpui::test]
fn a_message_keeps_the_transcripts_gap_and_its_actions_do_not_move_the_next_row(
    cx: &mut TestAppContext,
) {
    let (_kagan, window, _data) =
        show_chat_with(cx, vec![message("m1", "first"), message("m2", "second")]);
    wait_until(cx, |cx| shows(cx, window, "chat-message-2"));
    let words = bounds_of(cx, window, "chat-message-words-1");
    let next = bounds_of(cx, window, "chat-message-2");
    let gap = next.origin.y.as_f32() - (words.origin.y + words.size.height).as_f32();
    assert!(
        (gap - 8.).abs() <= 0.5,
        "the air under a message is the transcript's 8 pt: {gap}"
    );
    let top = next.origin.y.as_f32();
    crate::tests::sidebar::layout::hover_row(cx, window, "chat-message-1");
    wait_until(cx, |cx| shows(cx, window, "chat-copy-1"));
    let after = bounds_of(cx, window, "chat-message-2").origin.y.as_f32();
    assert!(
        (after - top).abs() <= 0.5,
        "the time and Copy take no room: the next row stayed at {top}, now {after}"
    );
}

fn show_approval(
    cx: &mut TestAppContext,
    kind: ToolKind,
    options: Vec<InteractionOption>,
    environment: Option<kg_domain::EnvironmentId>,
) -> (AnyWindowHandle, tempfile::TempDir) {
    show_approval_with_detail(cx, kind, options, environment, None)
}

fn show_approval_with_detail(
    cx: &mut TestAppContext,
    kind: ToolKind,
    options: Vec<InteractionOption>,
    environment: Option<kg_domain::EnvironmentId>,
    detail: Option<ApprovalDetail>,
) -> (AnyWindowHandle, tempfile::TempDir) {
    let (_kagan, window, data) = open(cx);
    let asked = PendingInteraction {
        id: PendingInteractionId("pn_1".into()),
        thread_id: ThreadId("thr_chat".into()),
        title: "opencode wants to run a command".into(),
        options,
        fields: None,
        detail,
        other: false,
        created_at: Timestamp(1),
    };
    let id = seed_thread_in(
        data.path(),
        environment,
        vec![
            tool(
                "t1",
                kind,
                ToolStatus::InProgress,
                "Run the tests",
                Some(serde_json::json!({"command": "cargo t"})),
                None,
            ),
            EventKind::Tool(ToolCall {
                id: "t1".into(),
                name: None,
                kind: Some(kind),
                title: Some("Run the tests".into()),
                status: Some(ToolStatus::Pending),
                input: Some(serde_json::json!({"command": "cargo t"})),
                output: None,
                diff: Vec::new(),
                locations: Vec::new(),
                approval: Some(asked.id.clone()),
            }),
        ],
    );
    let store = kg_store::Store::open(data.path().join("kagan.sqlite3")).unwrap();
    store.put_pending_interaction(&asked).unwrap();
    drop(store);
    // The chat and its question were written straight to the store, so read the workspace again.
    let reload = cx.update(|cx| {
        kg_core::Workspace::dispatch(
            kg_domain::Op::Thread(kg_domain::ThreadOp::SetPinned {
                id: id.clone(),
                pinned: false,
            }),
            cx,
        )
    });
    let _ = cx.foreground_executor().block_test(reload);
    wait_until(cx, |cx| shows(cx, window, &format!("thread-{}", id.0)));
    click(cx, window, &format!("thread-{}", id.0));
    wait_until(cx, |cx| shows(cx, window, "chat-transcript"));
    wait_until(cx, |cx| shows(cx, window, "chat-approval-pn_1"));
    (window, data)
}

fn permission_options() -> Vec<InteractionOption> {
    vec![
        InteractionOption {
            id: "reject-once".into(),
            label: "Deny".into(),
            description: None,
            role: Some(OptionRole::Destructive),
        },
        InteractionOption {
            id: "allow-once".into(),
            label: "Allow once".into(),
            description: None,
            role: Some(OptionRole::Primary),
        },
    ]
}

fn tool_with(
    id: &str,
    name: &str,
    kind: ToolKind,
    title: &str,
    input: serde_json::Value,
) -> EventKind {
    EventKind::Tool(ToolCall {
        id: id.into(),
        name: Some(name.into()),
        kind: Some(kind),
        title: Some(title.into()),
        status: Some(ToolStatus::Completed),
        input: Some(input),
        output: Some("one".into()),
        diff: Vec::new(),
        locations: Vec::new(),
        approval: None,
    })
}

#[gpui::test]
fn a_body_leads_to_where_it_points(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat_with(
        cx,
        vec![
            EventKind::Tool(ToolCall {
                id: "t1".into(),
                name: Some("mcp__github__list_issues".into()),
                kind: Some(ToolKind::Other),
                title: Some("List issues".into()),
                status: Some(ToolStatus::Completed),
                input: Some(serde_json::json!({"state": "open"})),
                output: Some(r#"[{"number":1},{"number":2}]"#.into()),
                diff: Vec::new(),
                locations: Vec::new(),
                approval: None,
            }),
            tool_with(
                "t2",
                "skill_load",
                ToolKind::Other,
                "Load a skill",
                serde_json::json!({"name": "rust-review"}),
            ),
            EventKind::Tool(ToolCall {
                id: "t3".into(),
                name: None,
                kind: Some(ToolKind::Edit),
                title: Some("Edited file".into()),
                status: Some(ToolStatus::Completed),
                input: Some(serde_json::json!({"file_path": "a.ts"})),
                output: None,
                diff: vec![kg_domain::ToolDiff {
                    path: "a.ts".into(),
                    old: Some("one".into()),
                    new: "two".into(),
                }],
                locations: Vec::new(),
                approval: None,
            }),
        ],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-work-1"));
    click(cx, window, "chat-work-1");
    wait_until(cx, |cx| {
        super::label(cx, window, "chat-items-1").as_str() == "2 items"
    });
    click(cx, window, "chat-work-2");
    wait_until(cx, |cx| shows(cx, window, "chat-link-skill-2"));
    click(cx, window, "chat-work-3");
    wait_until(cx, |cx| shows(cx, window, "chat-link-review-3"));
}

#[gpui::test]
fn an_mcp_row_names_its_tool_once(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat_with(
        cx,
        vec![EventKind::Tool(ToolCall {
            id: "t1".into(),
            name: Some("mcp__github__list_issues".into()),
            kind: Some(ToolKind::Other),
            title: Some("List issues".into()),
            status: Some(ToolStatus::Completed),
            input: Some(serde_json::json!({"state": "open"})),
            output: None,
            diff: Vec::new(),
            locations: Vec::new(),
            approval: None,
        })],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-work-1"));
    assert_eq!(
        super::label(cx, window, "chat-work-1"),
        "Called github.list_issues List issues"
    );
}

#[gpui::test]
fn the_approval_card_answers_through_the_question(cx: &mut TestAppContext) {
    let (window, _data) = show_approval(cx, ToolKind::Execute, permission_options(), None);
    wait_until(cx, |cx| shows(cx, window, "answer-chat-pn_1-allow-once"));
    wait_until(cx, |cx| shows(cx, window, "answer-chat-pn_1-reject-once"));
    assert_eq!(
        label(cx, window, "answer-chat-pn_1-allow-once"),
        "Allow once",
        "the answer's button has no name"
    );
    assert_eq!(label(cx, window, "answer-chat-pn_1-reject-once"), "Deny");
    // The card takes the box's place: one thing to do, in one place.
    assert!(!shows(cx, window, "chat-prompt"), "the box steps aside");
    assert!(!shows(cx, window, "chat-box"), "the card replaces the box");
    let (card_x, card_w) = span(cx, window, "chat-approval-pn_1").expect("the card");
    let (column_x, column_w) = span(cx, window, "chat-column").expect("the column");
    assert!(
        (card_x - column_x).abs() <= 0.5,
        "{card_x} against {column_x}"
    );
    assert!(
        (card_w - column_w).abs() <= 0.5,
        "the card is as wide as the box it took: {card_w} against {column_w}"
    );
    // A command that is waiting for permission has not started: it says so, with its own mark.
    assert_eq!(
        value_of(cx, window, "chat-work-1").as_deref(),
        Some("collapsed · waiting")
    );
    let name = label(cx, window, "chat-work-1");
    assert!(name.contains("Waiting to run command"), "{name}");
    assert!(!name.contains("Running command"), "{name}");
    // The line says where a command runs, read from the thread rather than guessed.
    assert_eq!(
        label(cx, window, "chat-approval-runs-pn_1"),
        "It runs in the thread's own folder."
    );
}

#[gpui::test]
fn the_approval_drawn_in_the_chat_leaves_one_row_in_the_drawer(cx: &mut TestAppContext) {
    let (window, _data) = show_approval(cx, ToolKind::Execute, permission_options(), None);
    show_panels(cx, window);
    let row = "needs-in-chat-pn_1";
    wait_until(cx, |cx| shows(cx, window, row));
    assert_eq!(label(cx, window, row), "Waiting in the chat below");
    assert!(
        !shows(cx, window, "question-pn_1"),
        "the same approval is drawn twice"
    );
    click(cx, window, row);
    cx.run_until_parked();
    assert_eq!(
        focused_of(cx, window, "answer-chat-pn_1-reject-once"),
        Some(true),
        "Enter on the row never reached the card"
    );
}

#[gpui::test]
fn a_new_approval_selects_the_questions_tab(cx: &mut TestAppContext) {
    let (window, _data) = show_approval(cx, ToolKind::Execute, permission_options(), None);
    show_panels(cx, window);
    // At the drawer's 280 points the row keeps Full screen beside the door, so Changes waits in
    // the `+N` gate with its whole label.
    click(cx, window, "right-tab-more");
    click(cx, window, "right-tab-all-changes");
    cx.run_until_parked();
    assert!(
        !shows(cx, window, "needs-in-chat-pn_1"),
        "the chosen Changes tab drew the Questions rows"
    );
    let thread = ThreadId("thr_chat".into());
    let asked = cx.update(|cx| {
        kg_core::Workspace::ask_for_person(
            Some(&thread),
            None,
            "A second command".into(),
            permission_options(),
            cx,
        )
    });
    cx.run_until_parked();
    let second = pending(cx, &thread)
        .into_iter()
        .find(|asked| asked.title == "A second command")
        .expect("the second permission waits")
        .id
        .0;
    wait_until(cx, |cx| shows(cx, window, "needs-in-chat-queue-pn_1"));
    assert!(shows(cx, window, "needs-in-chat-pn_1"));
    assert_eq!(
        label(cx, window, "needs-in-chat-pn_1"),
        "Waiting in the chat below",
        "the drawn approval's row"
    );
    let queued = "needs-in-chat-queue-pn_1".to_owned();
    assert_eq!(label(cx, window, &queued), "1 more waiting");
    let title = value_of(cx, window, "question-title-chat-pn_1").unwrap_or_default();
    assert!(title.contains("1 more waiting"), "{title}");
    // The queued row reaches a card, and the only card drawn is the first approval's.
    let mut reached = false;
    for _ in 0..40 {
        if focused_of(cx, window, &queued) == Some(true) {
            reached = true;
            break;
        }
        press_key(cx, window, "tab");
    }
    assert!(reached, "Tab never reached the queued row");
    press_key(cx, window, "enter");
    cx.run_until_parked();
    assert_eq!(
        focused_of(cx, window, "answer-chat-pn_1-reject-once"),
        Some(true),
        "the queued row's Enter did not focus the card that is drawn"
    );
    assert!(!shows(
        cx,
        window,
        &format!("answer-chat-{second}-reject-once")
    ));
    drop(asked);
}

// A queue of three draws one row for the card and one count for the whole queue, never a
// repeated number.
#[gpui::test]
fn a_queue_of_three_approvals_draws_one_count(cx: &mut TestAppContext) {
    let (window, _data) = show_approval(cx, ToolKind::Execute, permission_options(), None);
    show_panels(cx, window);
    let thread = ThreadId("thr_chat".into());
    let mut asks = Vec::new();
    for title in ["The second command", "The third command"] {
        asks.push(cx.update(|cx| {
            kg_core::Workspace::ask_for_person(
                Some(&thread),
                None,
                title.into(),
                permission_options(),
                cx,
            )
        }));
    }
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "needs-in-chat-queue-pn_1"));
    assert_eq!(
        label(cx, window, "needs-in-chat-pn_1"),
        "Waiting in the chat below"
    );
    assert_eq!(
        label(cx, window, "needs-in-chat-queue-pn_1"),
        "2 more waiting"
    );
    let rows: Vec<gpui::SharedString> = cx
        .update_window(window, |_, window, _| {
            crate::ui_registry::snapshots(window)
                .into_iter()
                .filter_map(|element| match element.path.last() {
                    Some(ElementId::Name(name))
                        if name.starts_with("needs-in-chat-")
                            && !name.ends_with("-title")
                            && !name.ends_with("-focus") =>
                    {
                        Some(element.label.unwrap_or_default())
                    }
                    _ => None,
                })
                .collect()
        })
        .unwrap();
    assert_eq!(rows.len(), 2, "the drawer drew {rows:?}");
    assert_ne!(rows[0], rows[1], "two rows say the same count");
    drop(asks);
}

#[gpui::test]
fn two_permissions_name_how_many_wait(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let id = seed_thread(data.path(), Vec::new());
    reveal(cx, window, &id);
    wait_until(cx, |cx| shows(cx, window, "chat-prompt"));

    let _first = cx.update(|cx| {
        kg_core::Workspace::ask_for_person(
            Some(&id),
            None,
            "The first one".into(),
            permission_options(),
            cx,
        )
    });
    let _second = cx.update(|cx| {
        kg_core::Workspace::ask_for_person(
            Some(&id),
            None,
            "The second one".into(),
            permission_options(),
            cx,
        )
    });
    cx.run_until_parked();
    let first = super::pending(cx, &id)
        .first()
        .expect("the questions wait")
        .id
        .clone();
    let title = format!("question-title-chat-{}", first.0);
    wait_until(cx, |cx| {
        value_of(cx, window, &title).is_some_and(|text| text.ends_with("· 1 more waiting"))
    });
}

#[gpui::test]
fn the_approval_card_lists_the_reject_first_and_the_filled_option_last(cx: &mut TestAppContext) {
    let mut options = permission_options();
    options.pop();
    let agent_order = vec![
        InteractionOption {
            id: "allow-once".into(),
            label: "Allow once".into(),
            description: None,
            role: Some(OptionRole::Primary),
        },
        InteractionOption {
            id: "allow-always".into(),
            label: "Always allow".into(),
            description: None,
            role: None,
        },
        options.remove(0),
    ];
    let (window, _data) = show_approval(cx, ToolKind::Execute, agent_order, None);
    wait_until(cx, |cx| {
        shows_within(
            cx,
            window,
            "answer-chat-pn_1-allow-always",
            "chat-approval-pn_1",
        )
    });
    let left = |cx: &mut TestAppContext, id: &str| {
        cx.update_window(window, |_, window, _| {
            crate::ui_registry::find(window, &ElementId::Name(id.into()))
                .map(|element| element.bounds.left())
        })
        .unwrap()
    };
    let deny = left(cx, "answer-chat-pn_1-reject-once").expect("the deny button");
    let always = left(cx, "answer-chat-pn_1-allow-always").expect("the always allow button");
    let once = left(cx, "answer-chat-pn_1-allow-once").expect("the allow once button");
    assert!(
        deny < always && always < once,
        "{deny:?} {always:?} {once:?}"
    );
}

#[gpui::test]
fn a_pending_permission_takes_the_place_of_the_box_and_gives_it_back(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let id = seed_thread(
        data.path(),
        vec![tool(
            "t1",
            ToolKind::Execute,
            ToolStatus::Pending,
            "Run the tests",
            Some(serde_json::json!({"command": "cargo t"})),
            None,
        )],
    );
    reveal(cx, window, &id);
    // A draft the person typed before the agent asked.
    let chat = cx
        .update(|cx| kagan.read(cx).chat_view())
        .expect("the chat on screen");
    cx.update_window(window, |_, window, cx| {
        chat.update(cx, |chat, cx| chat.set_draft("hi".into(), window, cx));
    })
    .unwrap();
    wait_until(cx, |cx| shows(cx, window, "chat-prompt"));
    click(cx, window, "chat-prompt");
    wait_until(cx, |cx| focused_of(cx, window, "chat-prompt") == Some(true));

    let _first = cx.update(|cx| {
        kg_core::Workspace::ask_for_person(
            Some(&id),
            None,
            "OpenCode wants to run a command".into(),
            permission_options(),
            cx,
        )
    });
    cx.run_until_parked();
    let asked = pending(cx, &id)
        .first()
        .expect("the question waits")
        .id
        .clone();
    let card = format!("chat-approval-{}", asked.0);
    wait_until(cx, |cx| shows(cx, window, &card));
    assert!(!shows(cx, window, "chat-prompt"), "the box steps aside");
    assert!(
        !shows(cx, window, "chat-send"),
        "one thing to do, in one place"
    );
    let name = label(cx, window, "chat-work-1");
    assert!(name.contains("Waiting to run command"), "{name}");
    // The card's own answers are there, in the order the card states: the one that grants
    // nothing first, the grant last.
    let deny = format!("answer-chat-{asked}-reject-once");
    let allow = format!("answer-chat-{asked}-allow-once");
    assert!(shows(cx, window, &deny));
    assert!(shows(cx, window, &allow));
    let left = |cx: &mut TestAppContext, id: &str| {
        cx.update_window(window, |_, window, _| {
            crate::ui_registry::find(window, &ElementId::Name(id.into()))
                .map(|element| element.bounds.left())
        })
        .unwrap()
    };
    assert!(
        left(cx, &deny) < left(cx, &allow),
        "the option that grants nothing comes first"
    );
    assert_eq!(
        focused_of(cx, window, &deny),
        Some(true),
        "a new approval gives its card the keyboard on the answer that grants nothing"
    );

    // The card answers through its own button, not the Questions pane's copy.
    click(cx, window, &allow);
    wait_until(cx, |cx| pending(cx, &id).is_empty());
    wait_until(cx, |cx| shows(cx, window, "chat-prompt"));
    assert_eq!(
        value_of(cx, window, "chat-prompt").as_deref(),
        Some("hi"),
        "the draft stayed through the card"
    );
    assert_eq!(
        focused_of(cx, window, "chat-prompt"),
        Some(true),
        "the box takes the focus back"
    );
}

#[gpui::test]
fn a_draft_waits_for_its_thread_across_a_switch(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let first = seed_running_thread(data.path(), Vec::new());
    let second = seed_sibling(data.path(), "thr_elsewhere");
    reveal(cx, window, &first);
    click(cx, window, "chat-prompt");
    cx.simulate_input(window, "keep me");
    wait_until(cx, |cx| {
        value_of(cx, window, "chat-prompt").as_deref() == Some("keep me")
    });

    wait_until(cx, |cx| shows(cx, window, &format!("thread-{}", second.0)));
    click(cx, window, &format!("thread-{}", second.0));
    wait_until(cx, |cx| {
        cx.update(|cx| kagan.read(cx).shown_thread(cx)) == Some(second.clone())
    });
    wait_until(cx, |cx| shows(cx, window, "chat-prompt"));
    assert_eq!(
        value_of(cx, window, "chat-prompt").as_deref(),
        Some(""),
        "another thread brings no draft with it"
    );

    click(cx, window, &format!("thread-{}", first.0));
    wait_until(cx, |cx| {
        cx.update(|cx| kagan.read(cx).shown_thread(cx)) == Some(first.clone())
    });
    wait_until(cx, |cx| shows(cx, window, "chat-prompt"));
    assert_eq!(
        value_of(cx, window, "chat-prompt").as_deref(),
        Some("keep me"),
        "the draft came back to its thread"
    );
    assert_eq!(
        focused_of(cx, window, "chat-prompt"),
        Some(true),
        "the box takes the focus back"
    );
    cx.dispatch_action(window, Undo);
    cx.run_until_parked();
    assert_eq!(
        value_of(cx, window, "chat-prompt").as_deref(),
        Some("keep me"),
        "a restored draft is not an edit to undo"
    );
    cx.simulate_input(window, "!");
    wait_until(cx, |cx| {
        value_of(cx, window, "chat-prompt").as_deref() == Some("keep me!")
    });
}

#[gpui::test]
fn deleting_a_thread_forgets_its_draft_and_keeps_another_threads(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let first = seed_running_thread(data.path(), Vec::new());
    let second = seed_sibling(data.path(), "thr_elsewhere");
    reveal(cx, window, &first);
    click(cx, window, "chat-prompt");
    cx.simulate_input(window, "keep me");
    click(cx, window, &format!("thread-{}", second.0));
    wait_until(cx, |cx| shows(cx, window, "chat-prompt"));
    click(cx, window, "chat-prompt");
    cx.simulate_input(window, "still here");
    click(cx, window, &format!("thread-{}", first.0));
    wait_until(cx, |cx| {
        value_of(cx, window, "chat-prompt").as_deref() == Some("keep me")
    });

    let deleting = cx.update(|cx| {
        Workspace::dispatch(
            Op::Thread(ThreadOp::Delete {
                id: first.clone(),
                approval_thread_id: Some(first.clone()),
            }),
            cx,
        )
    });
    wait_until(cx, |cx| !pending(cx, &first).is_empty());
    let asked = pending(cx, &first).remove(0);
    let answered = cx.update(|cx| Workspace::answer(&first, asked.id, "approve".into(), cx));
    cx.foreground_executor().block_test(answered).unwrap();
    cx.foreground_executor()
        .block_test(deleting)
        .expect("delete");
    wait_until(cx, |cx| !shows(cx, window, &format!("thread-{}", first.0)));

    assert_eq!(
        cx.update(|cx| crate::kagan::chat::draft::text_of(&first, cx)),
        None,
        "a deleted thread's draft goes with it"
    );
    assert_eq!(
        cx.update(|cx| crate::kagan::chat::draft::text_of(&second, cx))
            .as_deref(),
        Some("still here"),
        "another thread keeps its draft"
    );
    let _ = kagan;
}

// The draft is the person's own field: a drag keeps its selection, copies nothing and says
// nothing, so the next word typed replaces what is selected, as in any other field.
#[gpui::test]
fn releasing_a_drag_over_the_draft_keeps_its_selection_and_copies_nothing(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let id = seed_running_thread(data.path(), Vec::new());
    reveal(cx, window, &id);
    wait_until(cx, |cx| shows(cx, window, "chat-prompt"));
    click(cx, window, "chat-prompt");
    cx.simulate_input(window, "copy me");
    wait_until(cx, |cx| {
        value_of(cx, window, "chat-prompt").as_deref() == Some("copy me")
    });
    cx.update(|cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string("before".into())));

    drag_over_draft(cx, window);
    cx.run_until_parked();

    assert_eq!(
        clipboard(cx).as_deref(),
        Some("before"),
        "the draft copied its own words"
    );
    assert!(!shows(cx, window, "toast"), "the box copied and said so");
    assert_eq!(
        value_of(cx, window, "chat-prompt").as_deref(),
        Some("copy me"),
        "the draft survived the release"
    );
    cx.simulate_input(window, "!");
    wait_until(cx, |cx| {
        value_of(cx, window, "chat-prompt").as_deref() == Some("!")
    });
}

#[gpui::test]
fn the_copy_on_select_switch_off_leaves_the_clipboard_alone(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat_with(
        cx,
        vec![
            tool(
                "t1",
                ToolKind::Execute,
                ToolStatus::Completed,
                "Ran command",
                Some(serde_json::json!({"command": "ls"})),
                Some("line one\nline two"),
            ),
            message("m1", "Use cargo t here"),
        ],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-work-1"));
    click(cx, window, "chat-work-1");
    wait_until(cx, |cx| shows(cx, window, "chat-terminal-1"));
    wait_until(cx, |cx| shows(cx, window, "chat-message-2"));
    cx.update(|cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string("before".into())));

    set_preference(
        cx,
        kg_domain::prefs::TERMINAL_COPY_ON_SELECT,
        serde_json::json!(false),
    );
    drag_across_transcript(cx, window);
    cx.run_until_parked();
    assert_eq!(
        clipboard(cx).as_deref(),
        Some("before"),
        "the switch is off"
    );
    assert!(!shows(cx, window, "toast"), "nothing was copied to say");

    // The same drag copies once the switch is back on, so the gate, not the drag, kept it quiet.
    set_preference(
        cx,
        kg_domain::prefs::TERMINAL_COPY_ON_SELECT,
        serde_json::json!(true),
    );
    drag_across_transcript(cx, window);
    wait_until(cx, |cx| {
        clipboard(cx).is_some_and(|text| text.contains("line two"))
    });
}

fn drag_over_draft(cx: &mut TestAppContext, window: AnyWindowHandle) {
    let bounds = bounds_of(cx, window, "chat-prompt");
    let y = bounds.origin.y + px(8.);
    press(
        cx,
        window,
        point(bounds.origin.x + px(2.), y),
        1,
        Modifiers::default(),
    );
    drag_to(cx, window, point(bounds.right() - px(2.), y));
    release(
        cx,
        window,
        point(bounds.right() - px(2.), y),
        1,
        Modifiers::default(),
    );
}

// A drag across the transcript takes the words of a message and a tool's output, in reading
// order, as plain text: the message's `code` arrives without its backticks.
#[gpui::test]
fn a_drag_across_the_transcript_copies_its_words_in_reading_order(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat_with(
        cx,
        vec![
            tool(
                "t1",
                ToolKind::Execute,
                ToolStatus::Completed,
                "Ran command",
                Some(serde_json::json!({"command": "ls"})),
                Some("line one\nline two"),
            ),
            message("m1", "Use `cargo t` here"),
        ],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-work-1"));
    click(cx, window, "chat-work-1");
    wait_until(cx, |cx| shows(cx, window, "chat-terminal-1"));
    wait_until(cx, |cx| shows(cx, window, "chat-message-2"));
    cx.update(|cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string("before".into())));

    drag_across_transcript(cx, window);

    wait_until(cx, |cx| {
        clipboard(cx).is_some_and(|text| text.contains("line two"))
    });
    assert_eq!(
        clipboard(cx).as_deref(),
        Some("line one\nline two\nUse cargo t here"),
        "the output then the message, as the transcript reads"
    );
    assert_eq!(label(cx, window, "toast-message"), "Copied");
    assert!(
        !cx.update_window(window, |_, window, cx| TextSelection::has_selection(
            window, cx
        ))
        .unwrap(),
        "the copy took the highlight with its words"
    );
}

// Cmd+C in the draft is the field's own copy: it takes the words and says nothing, and the
// selection stays until the person types or clicks, as in any other field.
#[gpui::test]
fn a_keyboard_copy_of_the_draft_copies_it_and_says_nothing(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let id = seed_running_thread(data.path(), Vec::new());
    reveal(cx, window, &id);
    wait_until(cx, |cx| shows(cx, window, "chat-prompt"));
    click(cx, window, "chat-prompt");
    cx.simulate_input(window, "copy me");
    wait_until(cx, |cx| {
        value_of(cx, window, "chat-prompt").as_deref() == Some("copy me")
    });
    cx.simulate_keystrokes(window, "shift-home");
    cx.update(|cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string("before".into())));

    cx.dispatch_action(window, gpui_kit::component::input::Copy);

    wait_until(cx, |cx| clipboard(cx).as_deref() == Some("copy me"));
    assert!(
        !shows(cx, window, "toast"),
        "a field's own copy says nothing"
    );

    // The selection stayed: the next keystroke replaces the words instead of appending after them.
    cx.simulate_input(window, "!");
    wait_until(cx, |cx| {
        value_of(cx, window, "chat-prompt").as_deref() == Some("!")
    });
}

// The kit takes the keyboard to select the transcript's words, so the copy hands it back to the
// draft: the next keystrokes land there instead of being dropped.
#[gpui::test]
fn a_transcript_copy_leaves_the_keyboard_in_the_prompt(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_running_chat(
        cx,
        vec![
            tool(
                "t1",
                ToolKind::Execute,
                ToolStatus::Completed,
                "Ran command",
                Some(serde_json::json!({"command": "ls"})),
                Some("line one\nline two"),
            ),
            message("m1", "Use `cargo t` here"),
        ],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-work-1"));
    click(cx, window, "chat-work-1");
    wait_until(cx, |cx| shows(cx, window, "chat-terminal-1"));
    wait_until(cx, |cx| shows(cx, window, "chat-message-2"));
    click(cx, window, "chat-prompt");
    cx.simulate_input(window, "and then");
    wait_until(cx, |cx| {
        value_of(cx, window, "chat-prompt").as_deref() == Some("and then")
    });

    drag_across_transcript(cx, window);

    wait_until(cx, |cx| {
        clipboard(cx).is_some_and(|text| text.contains("line two"))
    });
    assert_eq!(
        focused_of(cx, window, "chat-prompt"),
        Some(true),
        "the keyboard came back to the draft"
    );
    cx.simulate_input(window, " more");
    wait_until(cx, |cx| {
        value_of(cx, window, "chat-prompt").as_deref() == Some("and then more")
    });
}

// Send is not a selection gesture: a press there copies nothing, even with the draft's words
// selected, because only the prompt's own text arms the copy.
#[gpui::test]
fn pressing_send_copies_no_part_of_the_draft(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let id = seed_running_thread(data.path(), Vec::new());
    reveal(cx, window, &id);
    wait_until(cx, |cx| shows(cx, window, "chat-prompt"));
    click(cx, window, "chat-prompt");
    cx.simulate_input(window, "copy me");
    wait_until(cx, |cx| {
        value_of(cx, window, "chat-prompt").as_deref() == Some("copy me")
    });
    cx.simulate_keystrokes(window, "shift-home");
    cx.update(|cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string("before".into())));

    let send = bounds_of(cx, window, "chat-send");
    let strip = bounds_of(cx, window, "page");
    let start = send.center();
    let end = point(strip.origin.x + px(16.), strip.bottom() - px(16.));
    press(cx, window, start, 1, Modifiers::default());
    drag_to(cx, window, end);
    release(cx, window, end, 1, Modifiers::default());

    cx.run_until_parked();
    assert_eq!(
        clipboard(cx).as_deref(),
        Some("before"),
        "Send is not a selection"
    );
    assert!(!shows(cx, window, "toast"), "and says nothing");
}

// Cmd+C repeats a copy the release already made: the chat says the word by its box, not a toast.
#[gpui::test]
fn a_keyboard_copy_of_the_transcripts_words_says_the_word(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat_with(
        cx,
        vec![
            tool(
                "t1",
                ToolKind::Execute,
                ToolStatus::Completed,
                "Ran command",
                Some(serde_json::json!({"command": "ls"})),
                Some("line one\nline two"),
            ),
            message("m1", "Use `cargo t` here"),
        ],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-work-1"));
    click(cx, window, "chat-work-1");
    wait_until(cx, |cx| shows(cx, window, "chat-terminal-1"));
    wait_until(cx, |cx| shows(cx, window, "chat-message-2"));
    set_preference(
        cx,
        kg_domain::prefs::TERMINAL_COPY_ON_SELECT,
        serde_json::json!(false),
    );

    drag_across_transcript(cx, window);
    wait_until(cx, |cx| {
        cx.update_window(window, |_, window, cx| {
            TextSelection::has_selection(window, cx)
        })
        .unwrap()
    });
    cx.update(|cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string("before".into())));

    cx.dispatch_action(window, gpui_kit::component::input::Copy);

    wait_until(cx, |cx| {
        clipboard(cx).is_some_and(|text| text.contains("line two"))
    });
    assert_eq!(label(cx, window, "toast-message"), "Copied");
    assert!(
        !cx.update_window(window, |_, window, cx| TextSelection::has_selection(
            window, cx
        ))
        .unwrap(),
        "the copy took the highlight with its words"
    );
}

// The command's lines all come before its output's, even though the two blocks sit in one row:
// their shared row is what once let the kit sort them at random.
#[gpui::test]
fn a_command_copies_before_its_output(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat_with(
        cx,
        vec![tool(
            "t1",
            ToolKind::Execute,
            ToolStatus::Completed,
            "Ran command",
            Some(serde_json::json!({"command": "printf one\necho two"})),
            Some("first output\nsecond output"),
        )],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-work-1"));
    click(cx, window, "chat-work-1");
    wait_until(cx, |cx| shows(cx, window, "chat-command-1"));
    wait_until(cx, |cx| shows(cx, window, "chat-terminal-1"));
    cx.update(|cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string("before".into())));

    let from = bounds_of(cx, window, "chat-command-1");
    let to = bounds_of(cx, window, "chat-terminal-1");
    let start = point(from.origin.x + px(10.), from.origin.y + px(6.));
    let end = point(to.right() - px(10.), to.bottom() - px(6.));
    press(cx, window, start, 1, Modifiers::default());
    drag_to(cx, window, end);
    release(cx, window, end, 1, Modifiers::default());

    wait_until(cx, |cx| {
        clipboard(cx).is_some_and(|text| text.contains("second output"))
    });
    assert_eq!(
        clipboard(cx).as_deref(),
        Some("printf one\necho two\nfirst output\nsecond output")
    );
}

// The release ends the gesture, not the panel's hitbox: dragged past the transcript and let go
// over the activity strip, the words still copy.
#[gpui::test]
fn a_transcript_drag_released_over_the_list_copies_it(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat_with(
        cx,
        vec![
            tool(
                "t1",
                ToolKind::Execute,
                ToolStatus::Completed,
                "Ran command",
                Some(serde_json::json!({"command": "ls"})),
                Some("line one\nline two"),
            ),
            message("m1", "Use cargo t here"),
        ],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-work-1"));
    click(cx, window, "chat-work-1");
    wait_until(cx, |cx| shows(cx, window, "chat-terminal-1"));
    wait_until(cx, |cx| shows(cx, window, "chat-message-2"));
    cx.update(|cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string("before".into())));

    let from = bounds_of(cx, window, "chat-terminal-1");
    let strip = bounds_of(cx, window, "page");
    let start = point(from.origin.x + px(10.), from.origin.y + px(6.));
    let end = point(strip.origin.x + px(16.), strip.bottom() - px(16.));
    press(cx, window, start, 1, Modifiers::default());
    drag_to(cx, window, end);
    release(cx, window, end, 1, Modifiers::default());

    wait_until(cx, |cx| {
        clipboard(cx).is_some_and(|text| text.contains("line two"))
    });
    assert_eq!(
        clipboard(cx).as_deref(),
        Some("line one\nline two\nUse cargo t here")
    );
}

// A release over the prompt box still copies the transcript above it, where a release used to
// stop at the box's own hitbox and strand the highlight.
#[gpui::test]
fn a_transcript_drag_released_over_the_prompt_box_copies_it(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat_with(cx, vec![message("m1", "Use cargo t here")]);
    wait_until(cx, |cx| shows(cx, window, "chat-message-1"));
    cx.update(|cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string("before".into())));

    let from = bounds_of(cx, window, "chat-message-1");
    let boxed = bounds_of(cx, window, "chat-box");
    let start = point(from.origin.x, from.origin.y + px(6.));
    let end = point(boxed.origin.x + px(40.), boxed.origin.y + px(20.));
    press(cx, window, start, 1, Modifiers::default());
    drag_to(cx, window, end);
    release(cx, window, end, 1, Modifiers::default());

    wait_until(cx, |cx| {
        clipboard(cx).as_deref() == Some("Use cargo t here")
    });
}

// The draft is the person's own field, so a release past its edge, over the activity strip, copies
// nothing and keeps the selection.
#[gpui::test]
fn a_draft_drag_released_over_the_list_copies_nothing(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let id = seed_running_thread(data.path(), Vec::new());
    reveal(cx, window, &id);
    wait_until(cx, |cx| shows(cx, window, "chat-prompt"));
    click(cx, window, "chat-prompt");
    cx.simulate_input(window, "copy me");
    wait_until(cx, |cx| {
        value_of(cx, window, "chat-prompt").as_deref() == Some("copy me")
    });
    cx.update(|cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string("before".into())));

    let from = bounds_of(cx, window, "chat-prompt");
    let strip = bounds_of(cx, window, "page");
    let start = point(from.origin.x + px(2.), from.origin.y + px(8.));
    let end = point(strip.origin.x + px(16.), strip.bottom() - px(16.));
    press(cx, window, start, 1, Modifiers::default());
    drag_to(cx, window, end);
    release(cx, window, end, 1, Modifiers::default());

    cx.run_until_parked();
    assert_eq!(
        clipboard(cx).as_deref(),
        Some("before"),
        "the draft copied its own words"
    );
    assert!(!shows(cx, window, "toast"), "the box copied and said so");
    assert_eq!(
        value_of(cx, window, "chat-prompt").as_deref(),
        Some("copy me"),
        "the drag kept the draft's words"
    );
}

// From a tool's first output line down past the message that follows it, in one held press: the
// tool draws first here, as a turn's work does before its answer.
fn drag_across_transcript(cx: &mut TestAppContext, window: AnyWindowHandle) {
    let from = bounds_of(cx, window, "chat-terminal-1");
    let to = bounds_of(cx, window, "chat-message-2");
    let (start, end) = (
        point(from.origin.x + px(10.), from.origin.y + px(6.)),
        point(to.right() - px(10.), to.origin.y + px(6.)),
    );
    press(cx, window, start, 1, Modifiers::default());
    drag_to(cx, window, end);
    release(cx, window, end, 1, Modifiers::default());
}

fn clipboard(cx: &mut TestAppContext) -> Option<String> {
    cx.update(|cx| cx.read_from_clipboard())
        .and_then(|item| item.text())
}

#[gpui::test]
fn the_approval_card_denies_from_its_own_button(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let id = seed_thread(
        data.path(),
        vec![tool(
            "t1",
            ToolKind::Execute,
            ToolStatus::Pending,
            "Run the tests",
            Some(serde_json::json!({"command": "cargo t"})),
            None,
        )],
    );
    reveal(cx, window, &id);
    wait_until(cx, |cx| shows(cx, window, "chat-prompt"));
    let _first = cx.update(|cx| {
        kg_core::Workspace::ask_for_person(
            Some(&id),
            None,
            "OpenCode wants to run a command".into(),
            permission_options(),
            cx,
        )
    });
    cx.run_until_parked();
    let asked = pending(cx, &id)
        .first()
        .expect("the question waits")
        .id
        .clone();
    let deny = format!("answer-chat-{}-reject-once", asked.0);
    wait_until(cx, |cx| shows(cx, window, &deny));
    click(cx, window, &deny);
    wait_until(cx, |cx| pending(cx, &id).is_empty());
    wait_until(cx, |cx| shows(cx, window, "chat-prompt"));
    assert!(
        !shows(cx, window, &format!("chat-approval-{}", asked.0)),
        "the card goes with the question it answered"
    );
}

#[gpui::test]
fn escape_leaves_a_card_it_cannot_cancel(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let id = seed_thread(data.path(), Vec::new());
    reveal(cx, window, &id);
    let _first = cx.update(|cx| {
        kg_core::Workspace::ask_for_person(
            Some(&id),
            None,
            "OpenCode wants to run a command".into(),
            permission_options(),
            cx,
        )
    });
    cx.run_until_parked();
    let asked = pending(cx, &id)
        .first()
        .expect("the question waits")
        .id
        .clone();
    let card = format!("chat-approval-{}", asked.0);
    wait_until(cx, |cx| shows(cx, window, &card));
    cx.dispatch_action(window, crate::kagan::CancelTurn);
    cx.run_until_parked();
    assert!(
        shows(cx, window, &card),
        "with no reply to cancel, Escape answers nothing"
    );
    assert!(
        !pending(cx, &id).is_empty(),
        "the question still waits for the person"
    );
}

#[gpui::test]
fn a_chats_permission_does_not_open_the_questions_pane(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let id = seed_thread(data.path(), Vec::new());
    reveal(cx, window, &id);
    wait_until(cx, |cx| !shows(cx, window, "right-tab-bar"));
    let _first = cx.update(|cx| {
        kg_core::Workspace::ask_for_person(
            Some(&id),
            None,
            "OpenCode wants to run a command".into(),
            permission_options(),
            cx,
        )
    });
    cx.run_until_parked();
    let asked = pending(cx, &id)
        .first()
        .expect("the question waits")
        .id
        .clone();
    wait_until(cx, |cx| {
        shows(cx, window, &format!("chat-approval-{}", asked.0))
    });
    // The card in the box's place is the one thing to do; the pane still lists it when opened.
    assert!(
        !cx.update(|cx| kagan.read(cx).right_open()),
        "the permission does not open the pane"
    );
    assert!(!shows(cx, window, "needs-you"));
    assert!(!shows(cx, window, &format!("question-{}", asked.0)));
}

#[gpui::test]
fn a_chats_question_replaces_the_prompt_box_and_the_pane_keeps_out_of_its_way(
    cx: &mut TestAppContext,
) {
    let (kagan, window, data) = open(cx);
    let id = seed_thread(data.path(), Vec::new());
    reveal(cx, window, &id);
    wait_until(cx, |cx| !shows(cx, window, "right-tab-bar"));
    let _asked = cx.update(|cx| {
        kg_core::Workspace::dispatch(
            kg_domain::Op::Thread(kg_domain::ThreadOp::Ask {
                id: id.clone(),
                title: "Ship it?".into(),
                options: permission_options(),
                describe: Vec::new(),
                other: false,
                fields: Some(vec![kg_domain::AskField::Boolean {
                    id: "beta".into(),
                    label: "Include it?".into(),
                    default: None,
                }]),
            }),
            cx,
        )
    });
    cx.run_until_parked();
    let asked = pending(cx, &id)
        .first()
        .expect("the question waits")
        .id
        .clone();
    // The card takes the prompt box's place, so the pane leaves it alone.
    wait_until(cx, |cx| shows(cx, window, &format!("ask-card-{}", asked.0)));
    assert!(
        !shows(cx, window, "chat-prompt"),
        "the card replaces the box while it waits"
    );
    assert!(shows(cx, window, &format!("ask-question-{}", asked.0)));
    assert!(!shows(cx, window, &format!("question-{}", asked.0)));
    // The card is the one place to answer, so the pane does not open to an empty Questions body.
    assert!(
        !cx.update(|cx| kagan.read(cx).right_open()),
        "the question does not open the pane"
    );
    assert!(!shows(cx, window, "needs-you-body"));
}

// A docked ask with two options and no Other row never offers a field it does not have.
#[gpui::test]
fn a_docked_ask_without_other_does_not_offer_typing(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let id = seed_thread(data.path(), Vec::new());
    reveal(cx, window, &id);
    let _asked = cx.update(|cx| {
        kg_core::Workspace::dispatch(
            kg_domain::Op::Thread(kg_domain::ThreadOp::Ask {
                id: id.clone(),
                title: "Ship it?".into(),
                options: permission_options(),
                describe: Vec::new(),
                other: false,
                fields: Some(Vec::new()),
            }),
            cx,
        )
    });
    cx.run_until_parked();
    let asked = pending(cx, &id)
        .first()
        .expect("the question waits")
        .id
        .clone();
    wait_until(cx, |cx| shows(cx, window, &format!("ask-card-{}", asked.0)));
    assert_eq!(
        value_of(cx, window, &format!("ask-why-{}", asked.0)).as_deref(),
        Some("Pick one."),
        "the hint promises no field the ask does not offer"
    );
}

// The pane is already open: a chat question leaves the tab it is on alone, rather than selecting
// Questions, which would draw an empty body because the card is docked in the composer.
#[gpui::test]
fn a_chats_question_keeps_an_open_pane_off_an_empty_questions_tab(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let id = seed_thread(data.path(), Vec::new());
    reveal(cx, window, &id);
    show_panels(cx, window);
    wait_until(cx, |cx| shows(cx, window, "right-tab-bar"));
    assert!(!shows(cx, window, "needs-you-body"), "Changes leads");
    let _asked = cx.update(|cx| {
        kg_core::Workspace::dispatch(
            kg_domain::Op::Thread(kg_domain::ThreadOp::Ask {
                id: id.clone(),
                title: "Ship it?".into(),
                options: permission_options(),
                describe: Vec::new(),
                other: false,
                fields: Some(Vec::new()),
            }),
            cx,
        )
    });
    cx.run_until_parked();
    let asked = pending(cx, &id)
        .first()
        .expect("the question waits")
        .id
        .clone();
    wait_until(cx, |cx| shows(cx, window, &format!("ask-card-{}", asked.0)));
    assert!(
        !shows(cx, window, "needs-you"),
        "the pane has nothing to list"
    );
    assert!(!shows(cx, window, "needs-you-body"));
}

#[gpui::test]
fn a_question_closes_the_list_left_open_over_the_box(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_running_chat(cx, vec![commands()]);
    wait_until(cx, |cx| shows(cx, window, "chat-prompt"));
    ui(
        cx,
        UiOp::Type {
            text: "/".into(),
            window: 0,
        },
    );
    wait_until(cx, |cx| shows(cx, window, "chat-picker-overlay"));
    let id = ThreadId("thr_chat".into());
    let _asked = cx.update(|cx| {
        kg_core::Workspace::dispatch(
            kg_domain::Op::Thread(kg_domain::ThreadOp::Ask {
                id: id.clone(),
                title: "Pick a path".into(),
                options: permission_options(),
                describe: Vec::new(),
                other: false,
                fields: None,
            }),
            cx,
        )
    });
    cx.run_until_parked();
    let asked = pending(cx, &id)
        .first()
        .expect("the question waits")
        .id
        .clone();
    wait_until(cx, |cx| shows(cx, window, &format!("ask-card-{}", asked.0)));
    assert!(
        !shows(cx, window, "chat-picker-overlay"),
        "the list stayed open under the question"
    );
}

#[gpui::test]
fn a_command_in_a_worktree_says_where_it_runs(cx: &mut TestAppContext) {
    let (window, _data) = show_approval(
        cx,
        ToolKind::Execute,
        permission_options(),
        Some(kg_domain::EnvironmentId("env_1".into())),
    );
    wait_until(cx, |cx| shows(cx, window, "chat-approval-runs-pn_1"));
    assert!(shows(cx, window, "chat-approval-value-pn_1"));
}

#[gpui::test]
fn a_chat_permission_card_with_detail_draws_the_command_once(cx: &mut TestAppContext) {
    let detail = ApprovalDetail {
        source: None,
        path: Some("/work/kagan".into()),
        powers: Vec::new(),
        caution: None,
        command: Some("cargo t".into()),
    };
    let (window, _data) = show_approval_with_detail(
        cx,
        ToolKind::Execute,
        permission_options(),
        None,
        Some(detail),
    );
    wait_until(cx, |cx| shows(cx, window, "chat-approval-value-pn_1"));
    assert_eq!(label(cx, window, "chat-approval-value-pn_1"), "cargo t");
    for part in [
        "approval-command-chat-pn_1",
        "approval-path-chat-pn_1",
        "approval-powers-chat-pn_1",
    ] {
        assert!(
            !shows(cx, window, part),
            "the chat card draws its own block, never the drawer's: {part}"
        );
    }
}

#[gpui::test]
fn the_transcript_follows_the_tail_and_offers_jump_to_latest(cx: &mut TestAppContext) {
    let events: Vec<EventKind> = (0..60)
        .map(|index| message(&format!("m{index}"), &format!("answer {index}")))
        .collect();
    let (_kagan, window, _data) = show_chat_with(cx, events);
    wait_until(cx, |cx| shows(cx, window, "chat-message-60"));
    // A wheel scroll up takes the list away from its tail.
    cx.update_window(window, |_, window, cx| {
        crate::ui_dispatch::scroll_within(
            window,
            &ElementId::Name("chat-message-60".into()),
            None,
            gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(1200.))),
            cx,
        )
        .expect("the transcript scrolls");
    })
    .unwrap();
    wait_until(cx, |cx| !shows(cx, window, "chat-message-60"));
    // The list is scrolled up, so the built-in Jump to latest button sits over the bottom of the
    // transcript. It is gpui-kit's own button, so it is clicked by its place, not an element id.
    cx.update_window(window, |_, window, cx| {
        let transcript = ElementId::Name("chat-transcript".into());
        let bounds = crate::ui_registry::find(window, &transcript)
            .expect("the transcript")
            .bounds;
        crate::ui_dispatch::click_at(
            window,
            gpui::point(bounds.center().x, bounds.bottom() - gpui::px(24.)),
            cx,
        );
    })
    .unwrap();
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "chat-message-60"));
}

#[gpui::test]
fn a_thread_with_fewer_than_three_prompts_draws_no_meridian(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat_with(cx, turns(2));
    wait_until(cx, |cx| shows(cx, window, "chat-message-4"));
    assert!(
        !shows(cx, window, "chat-meridian"),
        "two prompts are not a thread to find your way in"
    );
}

#[gpui::test]
fn a_thread_with_three_prompts_draws_the_meridian(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_meridian_chat_with(cx, turns(3));
    wait_until(cx, |cx| shows(cx, window, "chat-meridian"));
    assert!(shows(cx, window, "chat-meridian-tick-1"));
    assert!(shows(cx, window, "chat-meridian-tick-3"));
    assert_eq!(
        label(cx, window, "chat-meridian"),
        "Messages in this thread"
    );
}

// The rail keeps its own lane: a wide pane centers every message in the composer's column, a
// medium pane draws the rail beside the messages, and a narrow pane hides it rather than
// painting it over them. Resizing back restores the rail in the same centered column.
#[gpui::test]
fn the_meridian_never_paints_over_chat_messages(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_meridian_chat_with(cx, turns(5));
    cx.simulate_window_resize(window, gpui::size(gpui::px(1400.), gpui::px(900.)));
    wait_until(cx, |cx| shows(cx, window, "chat-meridian"));
    // Wide windows keep one centered column: every message sits inside the composer's column,
    // so no row shifts against the box below it.
    let (column_x, column_w) = span(cx, window, "chat-column").expect("the column");
    assert!(
        (column_w - 760.).abs() <= 1.,
        "the wide column is the shared one: {column_w}"
    );
    let mut drawn = 0;
    for seq in 1..=10_u64 {
        let name = format!("chat-message-{seq}");
        if !shows(cx, window, &name) {
            continue;
        }
        drawn += 1;
        let message = bounds_of(cx, window, &name);
        assert!(
            message.left() >= gpui::px(column_x) - gpui::px(1.),
            "{name} sits left of the shared column: {message:?} against {column_x}"
        );
        assert!(
            message.right() <= gpui::px(column_x + column_w) + gpui::px(1.),
            "{name} sits right of the shared column: {message:?} against {}",
            column_x + column_w,
        );
    }
    assert!(drawn >= 3, "the thread draws no messages to align");
    // The column no longer fills the pane, so the rail's lane is the messages' right edge.
    let wide = bounds_of(cx, window, "chat-meridian");
    cx.simulate_window_resize(window, gpui::size(gpui::px(1200.), gpui::px(720.)));
    cx.run_until_parked();
    wait_until(cx, |cx| {
        shows(cx, window, "chat-meridian")
            && bounds_of(cx, window, "chat-meridian").right() < wide.right() - gpui::px(1.)
    });
    let band = bounds_of(cx, window, "chat-meridian");
    let mut drawn = 0;
    for seq in 1..=10_u64 {
        let name = format!("chat-message-{seq}");
        if !shows(cx, window, &name) {
            continue;
        }
        drawn += 1;
        let message = bounds_of(cx, window, &name);
        assert!(
            message.right() <= band.left() + gpui::px(1.),
            "the rail paints over {name}: {message:?} over {band:?}"
        );
    }
    assert!(drawn >= 3, "the thread draws no messages to clear");
    // No room for the column and the lane: the rail hides instead of covering the messages.
    cx.simulate_window_resize(window, gpui::size(gpui::px(800.), gpui::px(720.)));
    cx.run_until_parked();
    wait_until(cx, |cx| !shows(cx, window, "chat-meridian"));
    // Room again: the rail comes back beside the same centered column.
    cx.simulate_window_resize(window, gpui::size(gpui::px(1400.), gpui::px(900.)));
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "chat-meridian"));
    let (column_x, _) = span(cx, window, "chat-column").expect("the column");
    let band = bounds_of(cx, window, "chat-meridian");
    let mut drawn = 0;
    for seq in 1..=10_u64 {
        let name = format!("chat-message-{seq}");
        if !shows(cx, window, &name) {
            continue;
        }
        drawn += 1;
        let message = bounds_of(cx, window, &name);
        assert!(
            message.left() >= gpui::px(column_x) - gpui::px(1.),
            "{name} sits left of the shared column after the resize back: {message:?}"
        );
        assert!(
            message.right() <= band.left() + gpui::px(1.),
            "the rail paints over {name} after the resize back: {message:?} over {band:?}"
        );
    }
    assert!(drawn >= 3, "the resize back draws no messages to clear");
}

#[gpui::test]
fn a_frame_maps_the_cached_marks_without_rebuilding_them(cx: &mut TestAppContext) {
    let (kagan, window, _data) = show_meridian_chat_with(cx, turns(25));
    wait_until(cx, |cx| shows(cx, window, "chat-meridian-tick-49"));
    let chat = cx
        .update(|cx| kagan.read(cx).chat_view())
        .expect("the chat on screen");
    let built = cx.update(|cx| chat.read(cx).mark_builds());
    cx.update_window(window, |_, window, cx| {
        crate::ui_dispatch::scroll_within(
            window,
            &ElementId::Name("chat-message-49".into()),
            None,
            gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(1200.))),
            cx,
        )
        .expect("the transcript scrolls");
    })
    .unwrap();
    wait_until(cx, |cx| shows(cx, window, "chat-meridian-tick-1"));
    assert_eq!(
        cx.update(|cx| chat.read(cx).mark_builds()),
        built,
        "scrolling redraws the marks without rebuilding their lines"
    );
    // A row change does rebuild the one mark it reached, so the counter proves the frame read.
    emit(
        cx,
        Event {
            thread_id: ThreadId("thr_chat".into()),
            seq: 51,
            at: Timestamp(3),
            kind: EventKind::Message {
                role: Role::User,
                text: "one more question".into(),
                message_id: Some("q25".into()),
                attachments: Vec::new(),
            },
        },
    );
    wait_until(cx, |cx| shows(cx, window, "chat-meridian-tick-51"));
    assert!(
        cx.update(|cx| chat.read(cx).mark_builds()) > built,
        "a new message adds its mark"
    );
}

#[gpui::test]
fn every_prompt_draws_a_tick_and_an_answer_draws_none(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_meridian_chat_with(cx, turns(5));
    wait_until(cx, |cx| shows(cx, window, "chat-meridian"));
    for seq in [1_u64, 3, 5, 7, 9] {
        assert!(
            shows(cx, window, &format!("chat-meridian-tick-{seq}")),
            "prompt {seq}"
        );
    }
    assert!(
        !shows(cx, window, "chat-meridian-tick-2"),
        "an answer draws no tick"
    );
    assert_eq!(label(cx, window, "chat-meridian-tick-1"), "question 0");
}

#[gpui::test]
fn a_tick_sits_at_its_prompt_share_of_the_line(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_meridian_chat_with(cx, turns(30));
    wait_until(cx, |cx| shows(cx, window, "chat-meridian-tick-1"));
    let line = bounds_of(cx, window, "chat-meridian-line");
    let top = line.origin.y.as_f32();
    let span = line.size.height.as_f32();
    // 30 turns make 60 rows, and the person's message of turn k is row 2k.
    for turn in [0_u16, 1, 15, 29] {
        let name = format!("chat-meridian-tick-{}", 2 * turn + 1);
        let want = top + span * f32::from(2 * turn) / 60.;
        let got = row_top(cx, window, &name);
        assert!(
            (got - want).abs() < 0.6,
            "turn {turn} sits at {got}, not {want}"
        );
        assert!(
            got >= top && got + height_of(cx, window, &name) <= top + span,
            "turn {turn} leaves the line"
        );
    }
}

#[gpui::test]
fn crowded_marks_merge_and_say_how_many_messages(cx: &mut TestAppContext) {
    let pairs = kg_domain::EVENTS_PAGE as usize / 2;
    let (_kagan, window, _data) = show_meridian_chat_with(cx, turns(pairs));
    wait_until(cx, |cx| shows(cx, window, "chat-meridian-tick-1"));
    let drawn: Vec<String> = (0..pairs as u64)
        .map(|turn| format!("chat-meridian-tick-{}", 2 * turn + 1))
        .filter(|name| shows(cx, window, name))
        .collect();
    assert!(
        drawn.len() < pairs,
        "{} marks for {pairs} messages",
        drawn.len()
    );
    // Merged marks sit at least the 8 px minimum apart, which is what caps the line's count.
    let mut last: Option<f32> = None;
    for name in &drawn {
        let top = row_top(cx, window, name);
        if let Some(last) = last {
            assert!(
                top - last >= 7.9,
                "{name} sits {:.2} px after the mark before it",
                top - last
            );
        }
        last = Some(top);
    }
    assert!(
        !shows(cx, window, "chat-meridian-tick-3"),
        "the next tick merged into the first"
    );
    let first = label(cx, window, "chat-meridian-tick-1");
    assert!(
        first.ends_with("messages"),
        "the merged tick names the count: {first}"
    );
}

// A 300-message thread stays a map, not a ladder: no two marks touch, whatever the length.
#[gpui::test]
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a transcript's line holds far fewer marks than usize counts"
)]
fn a_three_hundred_message_thread_never_becomes_a_ladder(cx: &mut TestAppContext) {
    let (kagan, window, _data) = show_meridian_chat_with(cx, turns(300));
    wait_until(cx, |cx| shows(cx, window, "chat-meridian"));
    scroll_back_to(cx, &kagan, window, 600);
    wait_until(cx, |cx| shows(cx, window, "chat-message-1"));
    let drawn: Vec<String> = (0..300_u64)
        .map(|turn| format!("chat-meridian-tick-{}", 2 * turn + 1))
        .filter(|name| shows(cx, window, name))
        .collect();
    assert!(!drawn.is_empty(), "the meridian draws no marks");
    let line = bounds_of(cx, window, "chat-meridian-line");
    let cap = (line.size.height.as_f32() / 8.).ceil() as usize + 1;
    assert!(
        drawn.len() <= cap,
        "{} marks in {} points: a ladder",
        drawn.len(),
        line.size.height.as_f32()
    );
    let mut last: Option<f32> = None;
    for name in &drawn {
        let top = row_top(cx, window, name);
        if let Some(last) = last {
            assert!(
                top - last >= 7.9,
                "{name} sits {:.2} below the mark before",
                top - last
            );
        }
        last = Some(top);
    }
}

#[gpui::test]
fn the_bar_marks_the_message_in_view_and_follows_the_scroll(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_meridian_chat_with(cx, turns(25));
    wait_until(cx, |cx| shows(cx, window, "chat-meridian-in-view"));
    let at_tail = row_top(cx, window, "chat-meridian-in-view");
    scroll_transcript(cx, window, 1200.);
    wait_until(cx, |cx| {
        (row_top(cx, window, "chat-meridian-in-view") - at_tail).abs() > 0.01
    });
    let moved = row_top(cx, window, "chat-meridian-in-view");
    assert!(
        moved < at_tail,
        "the bar stood still while the transcript scrolled"
    );
}

#[gpui::test]
fn a_hover_opens_the_ledger_after_a_moment(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_meridian_chat_with(cx, turns(25));
    wait_until(cx, |cx| shows(cx, window, "chat-meridian"));
    hover_meridian(cx, window);
    assert!(
        !shows(cx, window, "chat-ledger"),
        "a pointer crossing the margin is not yet a person looking"
    );
    cx.executor().advance_clock(Duration::from_millis(200));
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "chat-ledger"));
    assert!(shows(cx, window, "chat-ledger-row-50"), "the row in view");
    assert!(shows(cx, window, "chat-ledger-time-50"), "the time column");
    assert!(shows(cx, window, "chat-ledger-text-50"), "a message's line");
    // The ledger reads oldest first: the rows the card shows stand in thread order on the screen.
    let mut visible: Vec<f32> = Vec::new();
    for key in 1..=50_u64 {
        let name = format!("chat-ledger-row-{key}");
        if shows(cx, window, &name) {
            visible.push(row_top(cx, window, &name));
        }
    }
    assert!(visible.len() > 1, "the card drew one row");
    assert!(
        visible.windows(2).all(|pair| pair[0] < pair[1]),
        "the ledger is not oldest first: {visible:?}"
    );
    // The message in view is the row the scroll is at: the newest answer at the tail.
    assert_eq!(selected_of(cx, window, "chat-ledger-row-50"), Some(true));
}

#[gpui::test]
fn typing_filters_the_ledger(cx: &mut TestAppContext) {
    let (kagan, window, _data) = show_meridian_chat_with(cx, turns(25));
    wait_until(cx, |cx| shows(cx, window, "chat-meridian"));
    hover_meridian(cx, window);
    cx.executor().advance_clock(Duration::from_millis(200));
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "chat-ledger"));
    let search = cx.update(|cx| {
        kagan
            .read(cx)
            .chat_view()
            .unwrap()
            .read(cx)
            .meridian_search_focus(cx)
    });
    cx.update_window(window, |_, window, cx| window.focus(&search, cx))
        .unwrap();
    cx.simulate_keystrokes(window, "24");
    cx.run_until_parked();
    let query = cx.update(|cx| {
        kagan
            .read(cx)
            .chat_view()
            .unwrap()
            .read(cx)
            .meridian_query(cx)
    });
    assert_eq!(query, "24", "the field did not take the typing");
    wait_until(cx, |cx| shows(cx, window, "chat-ledger-row-49"));
    assert!(
        !shows(cx, window, "chat-ledger-row-1"),
        "the query narrowed the list"
    );
}

#[gpui::test]
fn a_ledger_row_reads_its_message_and_returns_the_keyboard_to_it(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_meridian_chat_with(cx, turns(25));
    wait_until(cx, |cx| shows(cx, window, "chat-meridian"));
    click(cx, window, "chat-meridian");
    wait_until(cx, |cx| shows(cx, window, "chat-ledger"));
    press_key(cx, window, "enter");
    wait_until(cx, |cx| {
        focused_of(cx, window, "chat-ledger-search") == Some(true)
    });
    cx.simulate_keystrokes(window, "up");
    cx.run_until_parked();
    let selected: Vec<u64> = (1..=50_u64)
        .filter(|key| selected_of(cx, window, &format!("chat-ledger-row-{key}")) == Some(true))
        .collect();
    assert_eq!(selected, [49], "the row the keyboard stands on");
    press_key(cx, window, "enter");
    wait_until(cx, |cx| shows(cx, window, "chat-message-49"));
    wait_until(cx, |cx| !shows(cx, window, "chat-ledger"));
    assert_eq!(
        focused_of(cx, window, "chat-meridian"),
        Some(true),
        "the keyboard came back to the transcript it read"
    );
}

#[gpui::test]
fn a_click_on_a_ledger_row_reads_and_closes_like_enter(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_meridian_chat_with(cx, turns(25));
    wait_until(cx, |cx| shows(cx, window, "chat-meridian"));
    click(cx, window, "chat-meridian");
    wait_until(cx, |cx| shows(cx, window, "chat-ledger"));
    click(cx, window, "chat-ledger-row-49");
    wait_until(cx, |cx| shows(cx, window, "chat-message-49"));
    wait_until(cx, |cx| !shows(cx, window, "chat-ledger"));
}

#[gpui::test]
fn escape_closes_the_ledger_back_to_the_meridian(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_meridian_chat_with(cx, turns(25));
    wait_until(cx, |cx| shows(cx, window, "chat-meridian"));
    click(cx, window, "chat-meridian");
    assert_eq!(
        focused_of(cx, window, "chat-meridian"),
        Some(true),
        "meridian not focused"
    );
    assert_eq!(
        focused_name(cx, window).as_deref(),
        Some("chat-meridian"),
        "focus is elsewhere"
    );
    wait_until(cx, |cx| shows(cx, window, "chat-ledger"));
    press_key(cx, window, "enter");
    assert_eq!(
        focused_name(cx, window).as_deref(),
        Some("chat-ledger-search"),
        "after enter"
    );
    wait_until(cx, |cx| {
        focused_of(cx, window, "chat-ledger-search") == Some(true)
    });
    press_key(cx, window, "escape");
    wait_until(cx, |cx| !shows(cx, window, "chat-ledger"));
    assert_eq!(
        focused_of(cx, window, "chat-meridian"),
        Some(true),
        "Escape unwinds one layer and stops on the meridian"
    );
}

#[gpui::test]
fn tab_to_the_meridian_draws_its_ledger(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_meridian_chat_with(cx, turns(25));
    wait_until(cx, |cx| shows(cx, window, "chat-meridian"));
    // A window that is not active dispatches no focus path, so the test activates it first.
    cx.update_window(window, |_, window, _| window.activate_window())
        .unwrap();
    cx.run_until_parked();
    click(cx, window, "chat-prompt");
    wait_until(cx, |cx| focused_of(cx, window, "chat-prompt") == Some(true));
    press_key(cx, window, "shift-tab");
    wait_until(cx, |cx| {
        focused_of(cx, window, "chat-meridian") == Some(true)
    });
    wait_until(cx, |cx| shows(cx, window, "chat-ledger"));
}

#[gpui::test]
fn a_click_away_closes_a_keys_opened_ledger(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_meridian_chat_with(cx, turns(25));
    wait_until(cx, |cx| shows(cx, window, "chat-meridian"));
    click(cx, window, "chat-meridian");
    wait_until(cx, |cx| shows(cx, window, "chat-ledger"));
    press_key(cx, window, "enter");
    wait_until(cx, |cx| {
        focused_of(cx, window, "chat-ledger-search") == Some(true)
    });
    click(cx, window, "chat-message-49");
    wait_until(cx, |cx| !shows(cx, window, "chat-ledger"));
}

#[gpui::test]
fn tab_away_closes_a_keys_opened_ledger(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_meridian_chat_with(cx, turns(25));
    wait_until(cx, |cx| shows(cx, window, "chat-meridian"));
    click(cx, window, "chat-meridian");
    wait_until(cx, |cx| shows(cx, window, "chat-ledger"));
    press_key(cx, window, "enter");
    wait_until(cx, |cx| {
        focused_of(cx, window, "chat-ledger-search") == Some(true)
    });
    press_key(cx, window, "tab");
    wait_until(cx, |cx| !shows(cx, window, "chat-ledger"));
}

// A hover-opened ledger waits for the pointer to arrive, so a path off both the rail and the card
// for a few frames does not take the card away under the hand.
#[gpui::test]
fn a_hover_opened_ledger_closes_after_the_linger(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_meridian_chat_with(cx, turns(25));
    wait_until(cx, |cx| shows(cx, window, "chat-meridian"));
    hover_meridian(cx, window);
    cx.executor().advance_clock(Duration::from_millis(200));
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "chat-ledger"));
    let message = bounds_of(cx, window, "chat-message-49");
    hover_to(cx, window, message.center());
    assert!(
        shows(cx, window, "chat-ledger"),
        "the card closed on the first move off the rail"
    );
    cx.executor().advance_clock(Duration::from_millis(400));
    cx.run_until_parked();
    wait_until(cx, |cx| !shows(cx, window, "chat-ledger"));
}

// The pointer leaves a low tick for the far corner of the card: the card must survive the walk.
#[gpui::test]
fn the_pointer_reaches_a_hover_opened_ledger_from_a_low_tick(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_meridian_chat_with(cx, turns(25));
    wait_until(cx, |cx| shows(cx, window, "chat-meridian"));
    let transcript = bounds_of(cx, window, "chat-transcript");
    let from = gpui::point(
        transcript.right() - gpui::px(30.),
        transcript.bottom() - gpui::px(50.),
    );
    hover_to(cx, window, from);
    cx.executor().advance_clock(Duration::from_millis(200));
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "chat-ledger"));
    let card = bounds_of(cx, window, "chat-ledger");
    let to = gpui::point(card.left() + gpui::px(6.), card.top() + gpui::px(6.));
    for step in [1_u8, 2, 3, 4, 5, 6, 7, 8] {
        let share = f32::from(step) / 8.;
        hover_to(
            cx,
            window,
            gpui::point(
                from.x + (to.x - from.x) * share,
                from.y + (to.y - from.y) * share,
            ),
        );
        assert!(
            shows(cx, window, "chat-ledger"),
            "the card closed {step} steps out from the rail"
        );
    }
}

// The card stands on the point the person aimed at, and never leaves the transcript.
#[gpui::test]
fn the_ledger_opens_at_the_point_that_was_hovered(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_meridian_chat_with(cx, turns(25));
    wait_until(cx, |cx| shows(cx, window, "chat-meridian"));
    let transcript = bounds_of(cx, window, "chat-transcript");
    let inset = gpui::px(8.);
    let x = transcript.right() - gpui::px(30.);
    hover_to(cx, window, gpui::point(x, transcript.top() + gpui::px(10.)));
    cx.executor().advance_clock(Duration::from_millis(200));
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "chat-ledger"));
    let high = bounds_of(cx, window, "chat-ledger");
    assert!(
        (high.top() - transcript.top() - inset).abs() < gpui::px(1.),
        "a point at the top put the card at {}, not {}",
        high.top(),
        transcript.top() + inset
    );
    // A low point centres the card on itself, and the bottom inset clamps it inside the chat.
    hover_to(
        cx,
        window,
        gpui::point(x, transcript.bottom() - gpui::px(50.)),
    );
    wait_until(cx, |cx| {
        let card = bounds_of(cx, window, "chat-ledger");
        (card.bottom() - (transcript.bottom() - inset)).abs() < gpui::px(1.)
    });
    let low = bounds_of(cx, window, "chat-ledger");
    assert!(
        low.top() > transcript.top() + gpui::px(100.),
        "the card stayed at the top: {low:?}"
    );
}

// Keyboard opening places the card at the message in view's own place on the line.
#[gpui::test]
fn tab_to_the_meridian_opens_the_ledger_at_the_message_in_view(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_meridian_chat_with(cx, turns(25));
    wait_until(cx, |cx| shows(cx, window, "chat-meridian-in-view"));
    let at_tail = row_top(cx, window, "chat-meridian-in-view");
    scroll_transcript(cx, window, 1200.);
    wait_until(cx, |cx| {
        (row_top(cx, window, "chat-meridian-in-view") - at_tail).abs() > 1.
    });
    cx.update_window(window, |_, window, _| window.activate_window())
        .unwrap();
    cx.run_until_parked();
    click(cx, window, "chat-prompt");
    wait_until(cx, |cx| focused_of(cx, window, "chat-prompt") == Some(true));
    press_key(cx, window, "shift-tab");
    wait_until(cx, |cx| focused_of(cx, window, "chat-jump") == Some(true));
    press_key(cx, window, "shift-tab");
    wait_until(cx, |cx| shows(cx, window, "chat-ledger"));
    let transcript = bounds_of(cx, window, "chat-transcript");
    let inset = gpui::px(8.);
    let bar = gpui::px(row_top(cx, window, "chat-meridian-in-view"));
    let card = bounds_of(cx, window, "chat-ledger");
    let want = (bar - card.size.height / 2.).clamp(
        transcript.top() + inset,
        transcript.bottom() - inset - card.size.height,
    );
    assert!(
        (card.top() - want).abs() < gpui::px(2.),
        "the keys opened the card at {}, not at the message in view's {want}",
        card.top()
    );
}

// Crossing from the rail into the card through the reserved gap moves no pixel of the card.
#[gpui::test]
fn crossing_from_the_rail_to_the_card_moves_nothing(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_meridian_chat_with(cx, turns(25));
    wait_until(cx, |cx| shows(cx, window, "chat-meridian"));
    let transcript = bounds_of(cx, window, "chat-transcript");
    let from = gpui::point(
        transcript.right() - gpui::px(30.),
        transcript.bottom() - gpui::px(50.),
    );
    hover_to(cx, window, from);
    cx.executor().advance_clock(Duration::from_millis(200));
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "chat-ledger"));
    let card = bounds_of(cx, window, "chat-ledger");
    // Cross to the card itself, then into the gap beside it: the card keeps every pixel.
    let to = card.center();
    for step in [1_u8, 2, 3, 4, 5, 6, 7, 8] {
        let share = f32::from(step) / 8.;
        hover_to(
            cx,
            window,
            gpui::point(
                from.x + (to.x - from.x) * share,
                from.y + (to.y - from.y) * share,
            ),
        );
        assert!(
            shows(cx, window, "chat-ledger"),
            "the card closed {step} steps out from the rail"
        );
        assert_eq!(
            bounds_of(cx, window, "chat-ledger"),
            card,
            "the card moved {step} steps out from the rail"
        );
    }
    let gap = gpui::point(card.right() + gpui::px(4.), card.center().y);
    hover_to(cx, window, gap);
    assert_eq!(
        bounds_of(cx, window, "chat-ledger"),
        card,
        "the card moved as the pointer crossed the gap"
    );
    hover_to(cx, window, card.center());
    assert_eq!(
        bounds_of(cx, window, "chat-ledger"),
        card,
        "the card moved back under the pointer"
    );
}

// A click on the rail opens the card at that place and pins it past the pointer leaving.
#[gpui::test]
fn a_click_on_the_rail_pins_the_ledger_open(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_meridian_chat_with(cx, turns(25));
    wait_until(cx, |cx| shows(cx, window, "chat-meridian-tick-41"));
    // 6 points into the tick's own 8-point band, the way a person aims at the mark.
    let band = bounds_of(cx, window, "chat-meridian-tick-band-41");
    cx.update_window(window, |_, window, cx| {
        crate::ui_dispatch::click_at(
            window,
            gpui::point(band.center().x, band.origin.y + gpui::px(6.)),
            cx,
        );
    })
    .unwrap();
    wait_until(cx, |cx| shows(cx, window, "chat-ledger"));
    let transcript = bounds_of(cx, window, "chat-transcript");
    let card = bounds_of(cx, window, "chat-ledger");
    assert!(
        card.top() > transcript.top() + gpui::px(60.),
        "the card opened at the top, not at the clicked tick: {card:?}"
    );
    let message = bounds_of(cx, window, "chat-message-49");
    hover_to(cx, window, message.center());
    cx.executor().advance_clock(Duration::from_millis(600));
    cx.run_until_parked();
    assert!(
        shows(cx, window, "chat-ledger"),
        "the pinned card closed when the pointer left"
    );
    press_key(cx, window, "escape");
    wait_until(cx, |cx| !shows(cx, window, "chat-ledger"));
}

// Typing narrows the list inside a card that keeps the room it opened with, so the field under
// the person's hand never moves.
#[gpui::test]
fn typing_never_moves_the_ledger_field_or_its_card(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_meridian_chat_with(cx, turns(25));
    wait_until(cx, |cx| shows(cx, window, "chat-meridian"));
    click(cx, window, "chat-meridian");
    wait_until(cx, |cx| shows(cx, window, "chat-ledger"));
    press_key(cx, window, "enter");
    wait_until(cx, |cx| {
        focused_of(cx, window, "chat-ledger-search") == Some(true)
    });
    let field = bounds_of(cx, window, "chat-ledger-search");
    let card = bounds_of(cx, window, "chat-ledger");
    cx.simulate_keystrokes(window, "24");
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "chat-ledger-row-49"));
    assert!(
        !shows(cx, window, "chat-ledger-row-1"),
        "the query narrowed the list"
    );
    assert_eq!(
        bounds_of(cx, window, "chat-ledger-search"),
        field,
        "the field moved under the person's hand"
    );
    assert_eq!(
        bounds_of(cx, window, "chat-ledger"),
        card,
        "the card moved as the query narrowed its list"
    );
}

// A press pins the card at that point, and a later move along the rail leaves it there.
#[gpui::test]
fn a_pinned_ledger_stays_where_it_was_pinned(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_meridian_chat_with(cx, turns(25));
    wait_until(cx, |cx| shows(cx, window, "chat-meridian-tick-band-3"));
    let pressed = bounds_of(cx, window, "chat-meridian-tick-band-3");
    cx.update_window(window, |_, window, cx| {
        crate::ui_dispatch::click_at(window, pressed.center(), cx);
    })
    .unwrap();
    wait_until(cx, |cx| shows(cx, window, "chat-ledger"));
    let pinned = bounds_of(cx, window, "chat-ledger");
    let far = bounds_of(cx, window, "chat-meridian-tick-band-41");
    hover_to(cx, window, far.center());
    cx.executor().advance_clock(Duration::from_millis(600));
    cx.run_until_parked();
    assert!(
        shows(cx, window, "chat-ledger"),
        "the pinned card closed when the pointer left it"
    );
    assert_eq!(
        bounds_of(cx, window, "chat-ledger"),
        pinned,
        "the pinned card followed the rail"
    );
}

// A press outside the rail and the card closes a pinned ledger, even below the transcript at the
// rail's own x, where a band test without the line's y range would keep it open.
#[gpui::test]
fn a_press_in_the_composer_closes_a_pinned_ledger(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_meridian_chat_with(cx, turns(25));
    wait_until(cx, |cx| shows(cx, window, "chat-meridian-tick-band-41"));
    let band = bounds_of(cx, window, "chat-meridian-tick-band-41");
    cx.update_window(window, |_, window, cx| {
        crate::ui_dispatch::click_at(window, band.center(), cx);
    })
    .unwrap();
    wait_until(cx, |cx| shows(cx, window, "chat-ledger"));
    let rail = bounds_of(cx, window, "chat-meridian");
    let prompt = bounds_of(cx, window, "chat-prompt");
    cx.update_window(window, |_, window, cx| {
        crate::ui_dispatch::click_at(window, gpui::point(rail.center().x, prompt.center().y), cx);
    })
    .unwrap();
    wait_until(cx, |cx| !shows(cx, window, "chat-ledger"));
}

#[gpui::test]
fn opt_arrows_step_between_prompts_without_the_ledger(cx: &mut TestAppContext) {
    let (kagan, window, _data) = show_meridian_chat_with(cx, turns(25));
    wait_until(cx, |cx| shows(cx, window, "chat-meridian"));
    // Escape first, so the meridian holds the keyboard with its ledger closed.
    click(cx, window, "chat-meridian");
    wait_until(cx, |cx| shows(cx, window, "chat-ledger"));
    press_key(cx, window, "escape");
    wait_until(cx, |cx| !shows(cx, window, "chat-ledger"));
    let before = chat_top(cx, &kagan);
    press_key(cx, window, "alt-up");
    wait_until(cx, |cx| chat_top(cx, &kagan) < before);
    assert!(
        !shows(cx, window, "chat-ledger"),
        "stepping opened the ledger"
    );
}

// How many rows the transcript holds: one page at open, more as the person scrolls up.
fn chat_rows(cx: &mut TestAppContext, kagan: &Entity<crate::kagan::Kagan>) -> usize {
    chat_state(cx, kagan).0
}

// The row at the top of the transcript's viewport.
fn chat_top(cx: &mut TestAppContext, kagan: &Entity<crate::kagan::Kagan>) -> usize {
    chat_state(cx, kagan).1
}

fn chat_state(
    cx: &mut TestAppContext,
    kagan: &Entity<crate::kagan::Kagan>,
) -> (usize, usize, bool) {
    cx.update(|cx| {
        kagan
            .read(cx)
            .chat_view()
            .expect("chat")
            .read(cx)
            .scroller_state(cx)
    })
}

// One wheel scroll over the transcript: a positive delta scrolls up, towards the older rows.
fn scroll_transcript(cx: &mut TestAppContext, window: AnyWindowHandle, by: f32) {
    cx.update_window(window, |_, window, cx| {
        crate::ui_dispatch::scroll_within(
            window,
            &ElementId::Name("chat-transcript".into()),
            None,
            gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(by))),
            cx,
        )
        .expect("the transcript scrolls");
    })
    .unwrap();
}

// Scrolls up over the page held and every page that joins above it, until `rows` are here.
fn scroll_back_to(
    cx: &mut TestAppContext,
    kagan: &Entity<crate::kagan::Kagan>,
    window: AnyWindowHandle,
    rows: usize,
) {
    for _ in 0..8 {
        while chat_top(cx, kagan) > 0 {
            scroll_transcript(cx, window, 20_000.);
        }
        if chat_rows(cx, kagan) >= rows {
            return;
        }
        // The oldest row held is in view, so the page above it is on its way.
        let held = chat_rows(cx, kagan);
        wait_until(cx, |cx| chat_rows(cx, kagan) > held);
    }
    panic!(
        "the pages above did not join: {rows} rows wanted, {} here",
        chat_rows(cx, kagan)
    );
}

// A transcript longer than its panel cuts the row at its top, which then fades instead of ending
// on a floating border, and away from the live end a named control a click and a screen reader
// reach is the one way back.
#[gpui::test]
fn a_scrolled_transcript_names_its_way_back_and_fades_its_top(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat_with(cx, turns(40));
    wait_until(cx, |cx| shows(cx, window, "chat-message-80"));
    assert!(
        shows(cx, window, "chat-top-fade"),
        "at the tail the top still cuts a row"
    );
    assert!(
        !shows(cx, window, "chat-jump"),
        "at the live end there is nowhere to go"
    );

    scroll_transcript(cx, window, 400.);
    wait_until(cx, |cx| shows(cx, window, "chat-jump"));
    assert_eq!(label(cx, window, "chat-jump"), "Jump to latest");
    assert_eq!(
        focused_of(cx, window, "chat-jump"),
        Some(false),
        "the way back is a Tab stop, not only a drawn circle"
    );

    click(cx, window, "chat-jump");
    wait_until(cx, |cx| !shows(cx, window, "chat-jump"));
}

// The top fade dissolves the cut row's words only: it ends where the kit's scroll bar lane begins,
// so the bar's head keeps its colour while the person scrolls back.
#[gpui::test]
fn the_transcripts_top_fade_ends_before_the_scroll_bar(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat_with(cx, turns(40));
    wait_until(cx, |cx| shows(cx, window, "chat-top-fade"));

    let fade = bounds_of(cx, window, "chat-top-fade");
    let transcript = bounds_of(cx, window, "chat-transcript");
    let lane = gpui_kit::component::scroll::Scrollbar::width();
    assert!(
        fade.right() <= transcript.right() - lane,
        "the fade ends at {:?}, inside the bar's {lane:?} lane at {:?}",
        fade.right(),
        transcript.right()
    );
}

// A chat opens on its newest page rather than reading its whole log: 600 events fold 200 rows,
// and the newest answer is the one on screen.
#[gpui::test]
fn a_chat_opens_on_its_newest_page(cx: &mut TestAppContext) {
    let (kagan, window, _data) = show_chat_with(cx, turns(300));
    wait_until(cx, |cx| shows(cx, window, "chat-message-600"));
    assert_eq!(
        chat_rows(cx, &kagan),
        kg_domain::EVENTS_PAGE as usize,
        "one page of rows, not the whole log"
    );
}

// The person scrolls up to the oldest row held, and the page above it joins.
#[gpui::test]
fn scrolling_to_the_top_loads_the_page_above(cx: &mut TestAppContext) {
    let (kagan, window, _data) = show_chat_with(cx, turns(300));
    wait_until(cx, |cx| shows(cx, window, "chat-message-600"));
    scroll_back_to(cx, &kagan, window, 600);
    wait_until(cx, |cx| shows(cx, window, "chat-message-1"));
    assert_eq!(
        chat_rows(cx, &kagan),
        600,
        "every page the person scrolled through is here"
    );
}

// A page starts at its oldest turn's first event, so a turn cut by a page boundary does not change
// shape when the page above joins: a 260-event turn opens as the one row the whole log folds to.
#[gpui::test]
fn a_page_ends_at_the_turn_that_holds_its_first_event(cx: &mut TestAppContext) {
    let mut events = vec![EventKind::TurnStarted];
    events.extend((1..=260).map(|step| {
        tool(
            &format!("t{step}"),
            ToolKind::Read,
            ToolStatus::Completed,
            &format!("Read file {step}.ts"),
            Some(serde_json::json!({"file_path": format!("{step}.ts")})),
            None,
        )
    }));
    events.push(EventKind::TurnEnded {
        outcome: kg_domain::TurnOutcome::Completed,
        error: None,
    });
    let (kagan, window, _data) = show_chat_with(cx, events);
    wait_until(cx, |cx| shows(cx, window, "chat-turn-2"));
    assert_eq!(
        chat_rows(cx, &kagan),
        1,
        "the newest page holds the whole turn, so it folds to the row the whole log folds to"
    );
    assert!(
        !shows(cx, window, "chat-work-2"),
        "the turn's steps fold under its row"
    );
}

// A chat shown again keeps the fold it had: the pages it loaded, and the rows the person opened.
#[gpui::test]
fn a_chat_shown_again_keeps_its_fold(cx: &mut TestAppContext) {
    let rows = 601;
    let mut events = turns(300);
    events.push(tool(
        "t1",
        ToolKind::Read,
        ToolStatus::Completed,
        "Read file auth.spec.ts",
        Some(serde_json::json!({"file_path": "auth.spec.ts"})),
        Some("one\ntwo"),
    ));
    let (kagan, window, data) = open(cx);
    let id = seed_thread(data.path(), events);
    let sibling = seed_sibling(data.path(), "thr_elsewhere");
    reveal(cx, window, &id);
    wait_until(cx, |cx| shows(cx, window, "chat-work-601"));
    click(cx, window, "chat-work-601");
    wait_until(cx, |cx| shows(cx, window, "chat-work-body-601"));
    scroll_back_to(cx, &kagan, window, rows);

    wait_until(cx, |cx| shows(cx, window, &format!("thread-{}", sibling.0)));
    click(cx, window, &format!("thread-{}", sibling.0));
    wait_until(cx, |cx| {
        cx.update(|cx| kagan.read(cx).shown_thread(cx)) == Some(sibling.clone())
    });
    click(cx, window, "thread-thr_chat");
    wait_until(cx, |cx| {
        cx.update(|cx| kagan.read(cx).shown_thread(cx) == Some(ThreadId("thr_chat".into())))
    });
    wait_until(cx, |cx| shows(cx, window, "chat-work-601"));
    assert_eq!(
        value_of(cx, window, "chat-work-601").as_deref(),
        Some("expanded · done"),
        "the row the person opened stays open"
    );
    assert_eq!(
        chat_rows(cx, &kagan),
        rows,
        "the pages the chat loaded are still here, not read again"
    );
}

#[gpui::test]
fn a_ledger_row_brings_its_message_into_view_and_is_the_turn_in_view(cx: &mut TestAppContext) {
    let (kagan, window, _data) = show_meridian_chat_with(cx, turns(25));
    wait_until(cx, |cx| shows(cx, window, "chat-meridian-tick-43"));
    assert!(
        !shows(cx, window, "chat-message-1"),
        "the first message is far above the tail"
    );
    click(cx, window, "chat-meridian");
    wait_until(cx, |cx| shows(cx, window, "chat-ledger"));
    press_key(cx, window, "enter");
    wait_until(cx, |cx| {
        focused_of(cx, window, "chat-ledger-search") == Some(true)
    });
    cx.simulate_keystrokes(window, "question");
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "chat-ledger-row-1"));
    press_key(cx, window, "enter");
    wait_until(cx, |cx| shows(cx, window, "chat-message-1"));
    assert_eq!(selected_of(cx, window, "chat-meridian-tick-1"), Some(true));
    assert_ne!(selected_of(cx, window, "chat-meridian-tick-49"), Some(true));
    assert_eq!(chat_top(cx, &kagan), 0, "the ledger read the oldest row");
}

#[gpui::test]
fn a_tick_and_its_target_leave_the_thumb_alone(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_meridian_chat_with(cx, turns(25));
    wait_until(cx, |cx| shows(cx, window, "chat-meridian-tick-1"));
    let transcript = bounds_of(cx, window, "chat-transcript");
    let tick = bounds_of(cx, window, "chat-meridian-tick-1");
    let band = bounds_of(cx, window, "chat-meridian");
    let line = bounds_of(cx, window, "chat-meridian-line");
    let bar = bounds_of(cx, window, "chat-meridian-in-view");
    // The kit's thumb keeps the 12 points nearest the panel edge, so no tick may paint over the
    // thumb's own lane; the tick is 9 points clear of it, the aim band 8.
    assert!(
        tick.right() <= transcript.right() - gpui::px(12.),
        "the tick runs into the thumb's lane: {tick:?}"
    );
    assert!(
        band.right() <= transcript.right() - gpui::px(20.),
        "the target runs into the thumb's lane: {band:?}"
    );
    assert!(
        band.size.width >= gpui::px(20.),
        "the target is only {} wide: {band:?}",
        band.size.width
    );
    assert!(
        bar.right() <= transcript.right() - gpui::px(12.),
        "the in-view bar runs into the thumb's lane: {bar:?}"
    );
    assert!(
        bar.left() <= line.left() && bar.right() >= line.right(),
        "the in-view bar does not cover the line: {bar:?} {line:?}"
    );
    assert!(
        (bar.center().x - line.center().x).abs() < gpui::px(0.5),
        "the in-view bar is not centred on the line: {bar:?} {line:?}"
    );
}

#[gpui::test]
fn a_press_on_the_thumb_still_drags_it(cx: &mut TestAppContext) {
    let (kagan, window, _data) = show_meridian_chat_with(cx, turns(25));
    wait_until(cx, |cx| shows(cx, window, "chat-message-49"));
    let scroller = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            kagan
                .read(cx)
                .chat_view()
                .expect("chat")
                .read(cx)
                .scroller_state(cx)
        })
    };
    // The transcript is longer than the panel, so the tail settles on a real row, above the last.
    wait_until(cx, |cx| scroller(cx).1 < scroller(cx).0);
    let (count, tail, _) = scroller(cx);
    let transcript = bounds_of(cx, window, "chat-transcript");
    // At the tail the thumb's bottom sits on the transcript's bottom. Press at the thumb's centre,
    // 6 px in from the panel edge, and drag it up: a press that moves is the kit's drag, not a
    // mark's.
    let from = gpui::point(
        transcript.right() - gpui::px(6.),
        transcript.bottom() - gpui::px(10.),
    );
    let to = gpui::point(from.x, from.y - gpui::px(200.));
    hover_to(cx, window, from);
    press(cx, window, from, 1, gpui::Modifiers::default());
    drag_to(cx, window, gpui::point(from.x, from.y - gpui::px(8.)));
    drag_to(cx, window, to);
    release(cx, window, to, 1, gpui::Modifiers::default());
    let (_, top, scrolled_up) = scroller(cx);
    // A drag moves the transcript partway up from the tail: a mark's click would leave the newest
    // turn's row at the top, and a stray track click would leave the tail where it was. Compare
    // rows against the tail rather than a fixed band, because row heights differ by platform.
    assert!(
        scrolled_up && top > 0 && top < tail,
        "the thumb's drag left row {top} of {count} at the top, not partway up from the tail's row {tail}"
    );
}

// The aim band sits 20 to 44 points in from the transcript's right edge.
fn hover_meridian(cx: &mut TestAppContext, window: AnyWindowHandle) {
    let transcript = bounds_of(cx, window, "chat-transcript");
    hover_to(
        cx,
        window,
        gpui::point(
            transcript.right() - gpui::px(30.),
            transcript.top() + gpui::px(40.),
        ),
    );
}

#[gpui::test]
fn escape_with_no_reply_open_says_nothing(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat(cx);
    cx.dispatch_action(window, crate::kagan::CancelTurn);
    cx.run_until_parked();
    assert!(!shows(cx, window, "note"));
}

#[gpui::test]
fn a_message_is_named_by_who_spoke_and_when(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat(cx);
    wait_until(cx, |cx| {
        value_of(cx, window, "chat-message-2").is_some_and(|text| text.contains("hi there"))
    });
    let agent = label(cx, window, "chat-message-2");
    assert!(
        agent.starts_with("OpenCode, "),
        "the program's short name and the time: {agent}"
    );
    assert!(!agent.contains("hi there"), "{agent}");
    let user = label(cx, window, "chat-message-1");
    assert!(user.starts_with("You, "), "{user}");
}

fn emit(cx: &mut TestAppContext, event: Event) {
    cx.update(|cx| {
        kg_core::Workspace::global(cx).update(cx, |_, cx| {
            cx.emit(kg_core::WorkspaceEvent::Event {
                event: Box::new(event),
                project_id: kg_domain::ProjectId("prj_kagan".into()),
            });
        });
    });
}

// The workspace's clock, the one the events are stamped with, so a live row's time can be read
// from the same clock the view reads it with.
fn now(cx: &mut TestAppContext) -> Timestamp {
    cx.update(|cx| Workspace::global(cx).read(cx).clock_now(cx))
}

fn agent_said(id: &ThreadId, seq: u64, text: &str) -> Event {
    Event {
        thread_id: id.clone(),
        seq,
        at: Timestamp(2),
        kind: EventKind::Message {
            role: Role::Agent,
            text: text.into(),
            message_id: None,
            attachments: Vec::new(),
        },
    }
}

#[gpui::test]
fn an_event_the_load_already_read_is_drawn_once(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat(cx);
    let id = ThreadId("thr_chat".into());
    wait_until(cx, |cx| {
        value_of(cx, window, "chat-message-2").is_some_and(|text| text.contains("hi there"))
    });
    emit(cx, agent_said(&id, 2, "hi there"));
    assert_eq!(
        value_of(cx, window, "chat-message-2").as_deref(),
        Some("hi there"),
        "the chunk the load already read is not written again"
    );
    emit(
        cx,
        Event {
            thread_id: id.clone(),
            seq: 3,
            at: Timestamp(3),
            kind: EventKind::Notice {
                severity: kg_domain::NoticeSeverity::Info,
                text: "and again".into(),
            },
        },
    );
    wait_until(cx, |cx| {
        value_of(cx, window, "chat-notice-3").is_some_and(|text| text.contains("and again"))
    });
}

#[gpui::test]
fn a_load_that_fails_still_draws_the_events_after_it(cx: &mut TestAppContext) {
    let (kagan, _window, data) = open(cx);
    // The store holds this thread and the workspace has never heard of it, so its load fails.
    let id = seed_acp_thread(data.path());
    let view = kagan.downgrade();
    let window = cx
        .add_window(|window, cx| {
            crate::kagan::chat::ChatView::new(
                id.clone(),
                view,
                crate::kagan::chat::Place::Center,
                window,
                cx,
            )
        })
        .into();
    cx.run_until_parked();
    assert!(!shows(cx, window, "chat-message-1"), "nothing was read");
    emit(cx, agent_said(&id, 1, "the first word"));
    wait_until(cx, |cx| {
        value_of(cx, window, "chat-message-1").as_deref() == Some("the first word")
    });
}

// A load that fails says why under the box, and showing the chat again reads the log once the
// workspace knows the thread.
#[gpui::test]
fn a_failed_load_says_why_and_a_second_showing_reads_again(cx: &mut TestAppContext) {
    let (kagan, _window, data) = open(cx);
    // The store holds this thread and the workspace has never heard of it, so its load fails.
    let id = seed_thread(data.path(), vec![message("a1", "the first word")]);
    let view = kagan.downgrade();
    let window = cx
        .add_window(|window, cx| {
            crate::kagan::chat::ChatView::new(
                id.clone(),
                view,
                crate::kagan::chat::Place::Center,
                window,
                cx,
            )
        })
        .into();
    cx.run_until_parked();
    assert!(
        value_of(cx, window, "chat-note")
            .is_some_and(|text| text.contains("Could not read this chat's log")),
        "the box says why the log is missing"
    );
    let chat = cx
        .update_window(window, |root, _, _| {
            root.downcast::<crate::kagan::chat::ChatView>().ok()
        })
        .unwrap()
        .expect("the chat is the window's root");
    refresh(cx, &id);
    cx.update_window(window, |_, window, cx| {
        chat.update(cx, |chat, cx| chat.reshown(window, cx));
    })
    .unwrap();
    wait_until(cx, |cx| {
        value_of(cx, window, "chat-note")
            .is_none_or(|text| !text.contains("Could not read this chat's log"))
    });
    wait_until(cx, |cx| {
        value_of(cx, window, "chat-message-1").as_deref() == Some("the first word")
    });
}

// A chat the person closed is not on screen, so a question for its thread must not be hidden by
// the pane's "drawn in a chat" rule.
#[gpui::test]
fn a_closed_embedded_chat_is_not_a_shown_thread(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let thread = ThreadId("thr_embed_closed".into());
    let chat = cx
        .update_window(window, |_, window, cx| {
            cx.new(|cx| {
                crate::kagan::chat::ChatView::new(
                    thread.clone(),
                    kagan.downgrade(),
                    crate::kagan::chat::Place::Embedded,
                    window,
                    cx,
                )
            })
        })
        .unwrap();
    assert!(
        cx.update(|cx| crate::kagan::chat::shown_threads(None, cx))
            .contains(&thread),
        "the open chat was not a shown thread"
    );
    drop(chat);
    assert!(
        !cx.update(|cx| crate::kagan::chat::shown_threads(None, cx))
            .contains(&thread),
        "a closed chat still reads as on screen"
    );
}

#[gpui::test]
fn a_rewritten_draft_undoes_with_the_normal_key(cx: &mut TestAppContext) {
    let (kagan, _window, _data) = open(cx);
    // A running thread, so the box takes typing; the view is drawn on its own so it has the key.
    let id = run_shell(cx);
    let handle = cx.add_window(|window, cx| {
        crate::kagan::chat::ChatView::new(
            id.clone(),
            kagan.downgrade(),
            crate::kagan::chat::Place::Center,
            window,
            cx,
        )
    });
    let chat = handle.root(cx).unwrap();
    let window: AnyWindowHandle = handle.into();
    wait_until(cx, |cx| shows(cx, window, "chat-prompt"));
    assert_eq!(disabled(cx, window, "chat-prompt"), Some(false));
    click(cx, window, "chat-prompt");
    wait_until(cx, |cx| focused_of(cx, window, "chat-prompt") == Some(true));
    cx.update_window(window, |_, window, cx| {
        chat.update(cx, |chat, cx| {
            chat.set_draft("improve: ".into(), window, cx);
        });
    })
    .unwrap();
    wait_until(cx, |cx| {
        value_of(cx, window, "chat-prompt").as_deref() == Some("improve: ")
    });
    cx.dispatch_action(window, Undo);
    wait_until(cx, |cx| {
        value_of(cx, window, "chat-prompt").as_deref() == Some("")
    });
}

#[gpui::test]
fn the_prompt_box_and_a_transcript_row_share_one_column(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat_with(
        cx,
        vec![
            message("m0", "hi there"),
            EventKind::Usage {
                used: 42_000,
                size: 200_000,
            },
        ],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-message-1"));
    // The scroller fills the panel, so its bar sits at the panel's edge, not in the words.
    let (panel_x, panel_w) = span(cx, window, "center").expect("the panel");
    let (transcript_x, transcript_w) = span(cx, window, "chat-transcript").expect("the scroller");
    assert!(
        (transcript_x - panel_x).abs() <= 0.5 && (transcript_w - panel_w).abs() <= 0.5,
        "the transcript's scroll area spans the panel: {transcript_x} + {transcript_w} against {panel_x} + {panel_w}"
    );
    let (row_x, row_w) = span(cx, window, "chat-message-1").expect("the message row");
    let (box_x, box_w) = span(cx, window, "chat-box").expect("the box");
    assert!(
        (row_x - box_x).abs() <= 0.5,
        "the row starts where the box does: {row_x} against {box_x}"
    );
    assert!(
        (row_w - box_w).abs() <= 0.5,
        "the row is as wide as the box: {row_w} against {box_w}"
    );
    let (prompt_x, prompt_w) = span(cx, window, "chat-prompt").expect("the text area");
    assert!(prompt_x >= box_x && prompt_x + prompt_w <= box_x + box_w);
    let (action_x, action_w) = span(cx, window, "chat-start-again").expect("the action");
    assert!(
        action_x >= box_x && action_x + action_w <= box_x + box_w,
        "Send, Cancel and Start again sit inside the box"
    );
    assert!(
        row_top(cx, window, "chat-usage") > row_top(cx, window, "chat-start-again"),
        "the facts under the box sit under the box"
    );
}

#[gpui::test]
fn an_empty_transcript_centers_one_quiet_line_in_the_column(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat_with(cx, Vec::new());
    wait_until(cx, |cx| shows(cx, window, "chat-empty"));
    let (empty_x, empty_w) = span(cx, window, "chat-empty").expect("the empty line");
    let (box_x, box_w) = span(cx, window, "chat-box").expect("the box");
    let (empty_mid, box_mid) = (empty_x + empty_w / 2., box_x + box_w / 2.);
    assert!(
        (empty_mid - box_mid).abs() <= 1.,
        "the empty line is centered over the box: {empty_mid} against {box_mid}"
    );
}

#[gpui::test]
fn a_chat_that_exited_says_it_once_and_offers_start_again(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat_with(
        cx,
        vec![
            EventKind::Started,
            EventKind::Exited {
                code: Some(0),
                signal: None,
            },
        ],
    );
    wait_until(cx, |cx| {
        hint_of(cx, window, "chat-prompt").as_deref()
            == Some("OpenCode stopped (exit 0). Start it again to send.")
    });
    assert!(shows(cx, window, "chat-start-again"));
    assert!(!shows(cx, window, "chat-send"), "one action, not two");
    assert!(
        !shows(cx, window, "ended"),
        "no second bar carries the same news"
    );
}

#[gpui::test]
fn a_stopped_chat_takes_no_typing_in_its_prompt(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat_with(
        cx,
        vec![
            EventKind::Started,
            EventKind::Exited {
                code: Some(0),
                signal: None,
            },
        ],
    );
    wait_until(cx, |cx| {
        hint_of(cx, window, "chat-prompt")
            .is_some_and(|hint| hint.starts_with("OpenCode stopped (exit 0)."))
    });
    assert_eq!(disabled(cx, window, "chat-prompt"), Some(true));
    click(cx, window, "chat-prompt");
    assert_eq!(
        focused_of(cx, window, "chat-prompt"),
        Some(true),
        "the box takes focus, and still takes no typing"
    );
    cx.simulate_keystrokes(window, "x");
    cx.run_until_parked();
    assert_eq!(
        value_of(cx, window, "chat-prompt").as_deref(),
        Some(""),
        "a stopped box keeps no typing"
    );
}

// The context row always names the project, even before the agent's first reading arrives.
#[gpui::test]
fn a_thread_without_a_reading_draws_only_its_project_chip(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat(cx);
    assert!(shows(cx, window, "chat-context"));
    assert_eq!(
        label(cx, window, "chat-project"),
        "Kagan project",
        "the chip names the project the header already names"
    );
    assert!(!shows(cx, window, "chat-state"), "no state word");
    // The gauge arrives with the agent's own reading, and the row comes with it.
    emit(
        cx,
        Event {
            thread_id: ThreadId("thr_chat".into()),
            seq: 3,
            at: Timestamp(3),
            kind: EventKind::Usage {
                used: 42_000,
                size: 200_000,
            },
        },
    );
    wait_until(cx, |cx| {
        value_of(cx, window, "chat-usage").as_deref() == Some("42K / 200K")
    });
    assert!(shows(cx, window, "chat-context"));
    assert_eq!(
        label(cx, window, "chat-usage"),
        "42K of 200K tokens in context",
        "the sentence is the gauge's name"
    );
}

#[gpui::test]
fn a_worktree_thread_names_the_branch_it_writes_on(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let id = seed_thread_in(
        data.path(),
        Some(kg_domain::EnvironmentId("env_kagan".into())),
        Vec::new(),
    );
    reveal(cx, window, &id);
    assert_eq!(
        value_of(cx, window, "chat-branch").as_deref(),
        Some("worktree"),
        "a worktree with no branch name is named by its folder"
    );
    assert!(!shows(cx, window, "chat-context-project"));
}

#[gpui::test]
fn a_running_box_asks_the_agent_by_name(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let id = seed_thread(data.path(), Vec::new());
    set_status(data.path(), &id, ThreadStatus::Active);
    reveal(cx, window, &id);
    wait_until(cx, |cx| {
        hint_of(cx, window, "chat-prompt").as_deref() == Some("Ask OpenCode…")
    });
}

#[gpui::test]
fn a_stopping_thread_says_so_where_its_action_sits(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let id = seed_thread(data.path(), Vec::new());
    set_status(data.path(), &id, ThreadStatus::Stopping);
    reveal(cx, window, &id);
    wait_until(cx, |cx| shows(cx, window, "chat-stopping"));
    assert_eq!(label(cx, window, "chat-stopping"), "Stopping…");
    assert_eq!(disabled(cx, window, "chat-stopping"), Some(true));
    assert!(
        !shows(cx, window, "chat-start-again"),
        "a stop on its way is not a stop that happened"
    );
}

#[gpui::test]
fn a_stopped_box_with_a_draft_shows_how_it_ended_under_it(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let id = seed_thread(
        data.path(),
        vec![
            EventKind::Started,
            EventKind::Exited {
                code: Some(1),
                signal: None,
            },
        ],
    );
    reveal(cx, window, &id);
    let chat = cx
        .update(|cx| kagan.read(cx).chat_view())
        .expect("the chat on screen");
    cx.update_window(window, |_, window, cx| {
        chat.update(cx, |chat, cx| chat.set_draft("one more".into(), window, cx));
    })
    .unwrap();
    wait_until(cx, |cx| shows(cx, window, "chat-note"));
    assert_eq!(
        value_of(cx, window, "chat-note").as_deref(),
        Some("OpenCode stopped (exit 1)."),
        "the draft hides the hint, so the line keeps the news"
    );
    assert_eq!(
        label(cx, window, "chat-note"),
        "Needs",
        "how the run ended is a Need: the person must start it again"
    );
}

fn set_status(data: &std::path::Path, id: &ThreadId, status: ThreadStatus) {
    let store = kg_store::Store::open(data.join("kagan.sqlite3")).unwrap();
    store.set_thread_status(id, status, Timestamp(1)).unwrap();
}

#[gpui::test]
fn the_plan_card_is_one_line_until_it_is_opened(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat_with(
        cx,
        vec![EventKind::Plan {
            entries: vec![
                kg_domain::PlanEntry {
                    text: "Reproduce it".into(),
                    status: kg_domain::PlanStatus::Completed,
                },
                kg_domain::PlanEntry {
                    text: "Fix it".into(),
                    status: kg_domain::PlanStatus::Pending,
                },
            ],
        }],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-card-plan"));
    assert!(
        !shows(cx, window, "chat-plan-1"),
        "the plan is the card over the box, not a transcript row"
    );
    assert_eq!(
        value_of(cx, window, "chat-card-plan").as_deref(),
        Some("collapsed, 1 of 2 done")
    );
    assert!(!shows(cx, window, "chat-card-plan-body"));
    click(cx, window, "chat-card-plan");
    wait_until(cx, |cx| shows(cx, window, "chat-card-plan-body"));
    assert_eq!(
        value_of(cx, window, "chat-card-plan").as_deref(),
        Some("expanded, 1 of 2 done")
    );
}

#[gpui::test]
fn the_plan_card_draws_its_title_on_one_row(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat_with(
        cx,
        vec![EventKind::Plan {
            entries: vec![kg_domain::PlanEntry {
                text: "Fix it".into(),
                status: kg_domain::PlanStatus::Pending,
            }],
        }],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-card-plan"));
    let bounds = |cx: &mut TestAppContext, id: &str| {
        cx.update_window(window, |_, window, _| {
            crate::ui_registry::find(window, &ElementId::Name(id.into()))
                .map(|element| element.bounds)
        })
        .unwrap()
        .unwrap_or_else(|| panic!("{id}"))
    };
    let card = bounds(cx, "chat-card-plan");
    let title = bounds(cx, "chat-card-plan-title");
    assert!(
        title.origin.y >= card.origin.y && title.bottom() <= card.bottom(),
        "the title sits in the card's one row: {title:?} against {card:?}"
    );
}

#[gpui::test]
fn the_plan_card_goes_when_the_turn_ends(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat_with(
        cx,
        vec![
            EventKind::TurnStarted,
            EventKind::Plan {
                entries: vec![kg_domain::PlanEntry {
                    text: "Fix it".into(),
                    status: kg_domain::PlanStatus::Pending,
                }],
            },
            EventKind::TurnEnded {
                outcome: kg_domain::TurnOutcome::Completed,
                error: None,
            },
        ],
    );
    wait_until(cx, |cx| !shows(cx, window, "chat-card-plan"));
    assert!(
        !shows(cx, window, "chat-turn-3"),
        "the plan belongs to the turn that drew it, and it draws no row"
    );
}

#[gpui::test]
fn the_child_threads_card_counts_the_ones_that_run(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let parent = seed_thread(data.path(), Vec::new());
    let child = seed_child(
        data.path(),
        &parent,
        "thr_child_run",
        "Review the migration",
        ThreadStatus::Active,
    );
    seed_child(
        data.path(),
        &parent,
        "thr_child_idle",
        "An older one",
        ThreadStatus::Idle,
    );
    reveal(cx, window, &parent);
    wait_until(cx, |cx| shows(cx, window, "chat-card-children"));
    assert_eq!(
        value_of(cx, window, "chat-card-children").as_deref(),
        Some("collapsed, 1")
    );
    assert!(!shows(cx, window, "chat-card-children-body"));
    click(cx, window, "chat-card-children");
    wait_until(cx, |cx| shows(cx, window, "chat-card-children-body"));
    assert!(shows(cx, window, &format!("chat-card-child-{}", child.0)));
}

#[gpui::test]
fn a_child_row_in_the_card_opens_that_child(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let parent = seed_thread(data.path(), Vec::new());
    let child = seed_child(
        data.path(),
        &parent,
        "thr_child_open",
        "Review the migration",
        ThreadStatus::Active,
    );
    reveal(cx, window, &parent);
    wait_until(cx, |cx| shows(cx, window, "chat-card-children"));
    click(cx, window, "chat-card-children");
    wait_until(cx, |cx| {
        shows(cx, window, &format!("chat-card-child-{}", child.0))
    });
    click(cx, window, &format!("chat-card-child-{}", child.0));
    assert_eq!(shown(cx, &kagan), Some(child.clone()));
}

#[gpui::test]
fn a_child_row_in_the_card_opens_from_the_keys(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let parent = seed_thread(data.path(), Vec::new());
    let child = seed_child(
        data.path(),
        &parent,
        "thr_child_keys",
        "Review the migration",
        ThreadStatus::Active,
    );
    reveal(cx, window, &parent);
    wait_until(cx, |cx| shows(cx, window, "chat-card-children"));
    click(cx, window, "chat-card-children");
    let row = format!("chat-card-child-{}", child.0);
    wait_until(cx, |cx| shows(cx, window, &row));
    for _ in 0..20 {
        if focused_of(cx, window, &row) == Some(true) {
            break;
        }
        press_key(cx, window, "tab");
    }
    assert_eq!(
        focused_of(cx, window, &row),
        Some(true),
        "{row} never took focus"
    );
    press_key(cx, window, "enter");
    assert_eq!(shown(cx, &kagan), Some(child.clone()));
}

#[gpui::test]
fn an_archived_chat_offers_no_way_on(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let id = seed_thread_in(
        data.path(),
        Some(kg_domain::EnvironmentId("env_kagan".into())),
        vec![
            EventKind::Started,
            EventKind::Exited {
                code: Some(0),
                signal: None,
            },
        ],
    );
    reveal(cx, window, &id);
    wait_until(cx, |cx| shows(cx, window, "chat-start-again"));
    assert!(
        shows(cx, window, "chat-more"),
        "a stopped chat keeps its quiet ways behind one menu"
    );
    cx.dispatch_action(window, crate::kagan::ArchiveThread);
    wait_until(cx, |cx| thread_record(cx, &id).archived_at.is_some());
    // An archived row is only reachable from the archived list, and opening it shows the chat
    // again, read only.
    click(cx, window, "archived");
    wait_until(cx, |cx| shows(cx, window, &format!("thread-{}", id.0)));
    click(cx, window, &format!("thread-{}", id.0));
    wait_until(cx, |cx| {
        hint_of(cx, window, "chat-prompt").as_deref() == Some("This thread is archived")
    });
    assert!(
        !shows(cx, window, "chat-note"),
        "the archived box says it once, in its hint"
    );
    assert!(!shows(cx, window, "chat-start-again"));
    assert!(
        !shows(cx, window, "chat-more"),
        "an archived chat offers no way on"
    );
}

#[gpui::test]
fn a_stopped_chats_more_menu_opens_the_start_screen_and_saves_diagnostics(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let id = seed_thread_in(
        data.path(),
        Some(kg_domain::EnvironmentId("env_kagan".into())),
        vec![
            EventKind::Started,
            EventKind::Failed {
                error: Some("no such file or directory".into()),
            },
        ],
    );
    reveal(cx, window, &id);
    wait_until(cx, |cx| shows(cx, window, "chat-more"));
    click(cx, window, "chat-more");
    wait_until(cx, |cx| shows(cx, window, "chat-new-thread"));
    assert!(shows(cx, window, "chat-save-diagnostics"));
    click(cx, window, "chat-new-thread");
    wait_until(cx, |cx| shows(cx, window, "start-summary"));
    super::press_key(cx, window, "escape");
    wait_until(cx, |cx| shows(cx, window, "chat-more"));

    click(cx, window, "chat-more");
    wait_until(cx, |cx| shows(cx, window, "chat-save-diagnostics"));
    click(cx, window, "chat-save-diagnostics");
    let folder = data.path().join("diagnostics");
    wait_until(cx, |_cx| {
        std::fs::read_dir(&folder).is_ok_and(|entries| {
            entries
                .filter_map(Result::ok)
                .any(|entry| entry.path().extension().is_some_and(|ext| ext == "txt"))
        })
    });
}

#[gpui::test]
fn a_stopped_chat_with_nothing_quiet_to_offer_draws_no_more_menu(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat_with(
        cx,
        vec![
            EventKind::Started,
            EventKind::Exited {
                code: Some(0),
                signal: None,
            },
        ],
    );
    assert!(shows(cx, window, "chat-start-again"));
    assert!(!shows(cx, window, "chat-more"));
}

#[gpui::test]
fn a_chat_that_failed_says_why(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat_with(
        cx,
        vec![
            EventKind::Started,
            EventKind::Failed {
                error: Some("no such file or directory".into()),
            },
        ],
    );
    wait_until(cx, |cx| {
        hint_of(cx, window, "chat-prompt").as_deref()
            == Some("no such file or directory Start it again to send.")
    });
}

#[gpui::test]
fn a_card_opens_and_closes_from_the_keyboard(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat_with(
        cx,
        vec![EventKind::Plan {
            entries: vec![kg_domain::PlanEntry {
                text: "Reproduce it".into(),
                status: kg_domain::PlanStatus::Pending,
            }],
        }],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-card-plan"));
    // A click opens the card and gives it the keyboard; Enter closes it, and Space opens it again.
    click(cx, window, "chat-card-plan");
    wait_until(cx, |cx| shows(cx, window, "chat-card-plan-body"));
    cx.simulate_keystrokes(window, "enter");
    cx.run_until_parked();
    wait_until(cx, |cx| !shows(cx, window, "chat-card-plan-body"));
    cx.simulate_keystrokes(window, "space");
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "chat-card-plan-body"));
}

#[gpui::test]
fn a_chat_with_no_mode_offer_has_no_chip(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_running_chat(cx, Vec::new());
    wait_until(cx, |cx| shows(cx, window, "chat-prompt"));
    assert!(
        !shows(cx, window, "chat-option-mode"),
        "no offer, no chip: an agent that names no mode shows none"
    );
}

#[gpui::test]
fn the_composer_reports_every_tab_stop(cx: &mut TestAppContext) {
    let (_kagan, window, _data) =
        show_running_chat(cx, vec![described_model("opus", SEARCHABLE_MODELS)]);
    wait_until(cx, |cx| shows(cx, window, "chat-prompt"));
    click(cx, window, "chat-prompt");
    let mut names = Vec::new();
    for step in 0..2 {
        cx.simulate_keystrokes(window, "tab");
        cx.run_until_parked();
        let name = focused_name(cx, window);
        assert!(name.is_some(), "tab {step} left nothing focused");
        names.push(name.unwrap_or_default());
    }
    assert!(
        names.iter().any(|name| name == "chat-attach")
            && names.iter().any(|name| name == "chat-model-chip"),
        "the composer's controls report the focus: {names:?}"
    );
}

// The mode and the + menus are floating cards, so the keyboard must choose a row and never walk
// out leaving the card open behind it.
#[gpui::test]
fn a_mode_is_picked_from_the_keyboard_alone(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_running_chat(
        cx,
        vec![mode("default", &[("default", "Manual"), ("plan", "Plan")])],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-option-mode"));
    click(cx, window, "chat-prompt");
    // The box's Tab order starts with +, then the mode chip.
    for _ in 0..2 {
        cx.simulate_keystrokes(window, "tab");
        cx.run_until_parked();
    }
    assert_eq!(
        focused_name(cx, window).as_deref(),
        Some("chat-option-mode")
    );
    cx.simulate_keystrokes(window, "enter");
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "chat-option-mode-plan"));
    assert_eq!(
        focused_name(cx, window).as_deref(),
        Some("chat-option-mode-default"),
        "the card opens on the value in force"
    );
    // Tab closes the card back to the chip: it must never walk out and leave it open.
    cx.simulate_keystrokes(window, "tab");
    cx.run_until_parked();
    assert!(!shows(cx, window, "chat-option-mode-plan"));
    assert_eq!(
        focused_name(cx, window).as_deref(),
        Some("chat-option-mode")
    );
    cx.simulate_keystrokes(window, "enter");
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "chat-option-mode-plan"));
    assert_eq!(
        focused_name(cx, window).as_deref(),
        Some("chat-option-mode-default")
    );
    cx.simulate_keystrokes(window, "down");
    cx.run_until_parked();
    assert_eq!(
        focused_name(cx, window).as_deref(),
        Some("chat-option-mode-plan")
    );
    cx.simulate_keystrokes(window, "enter");
    cx.run_until_parked();
    // The seeded chat has no live agent to take the change, so the refusal naming Plan is the
    // proof the row was chosen rather than the card closed.
    wait_until(cx, |cx| {
        value_of(cx, window, "chat-note")
            .is_some_and(|text| text.contains("Could not change Mode to Plan"))
    });
    assert!(!shows(cx, window, "chat-option-mode-plan"));
    assert_eq!(
        focused_name(cx, window).as_deref(),
        Some("chat-option-mode"),
        "the pick hands the keyboard back to the chip"
    );
}

#[gpui::test]
fn the_attach_menu_opens_on_its_row_and_closes_back_to_the_button(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_running_chat(cx, Vec::new());
    wait_until(cx, |cx| shows(cx, window, "chat-prompt"));
    click(cx, window, "chat-attach");
    wait_until(cx, |cx| shows(cx, window, "chat-attach-files"));
    assert_eq!(focused_of(cx, window, "chat-attach-files"), Some(true));
    // Tab closes the card back to the + button, so the menu is never left open behind it.
    cx.simulate_keystrokes(window, "tab");
    cx.run_until_parked();
    assert!(!shows(cx, window, "chat-attach-files"));
    assert_eq!(focused_name(cx, window).as_deref(), Some("chat-attach"));
    // Escape closes it the same way.
    cx.simulate_keystrokes(window, "enter");
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "chat-attach-files"));
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
    wait_until(cx, |cx| !shows(cx, window, "chat-attach-files"));
    assert_eq!(focused_name(cx, window).as_deref(), Some("chat-attach"));
}

// The dialog is modal and the row that opened it is gone, so cancelling or confirming a risky mode
// must give the keyboard back to the chip rather than leaving it nowhere.
#[gpui::test]
fn a_risky_mode_picked_from_the_keyboard_hands_the_chip_back(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_running_chat(
        cx,
        vec![mode(
            "default",
            &[
                ("default", "Manual"),
                ("bypassPermissions", "Bypass permissions"),
            ],
        )],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-option-mode"));
    click(cx, window, "chat-prompt");
    for _ in 0..2 {
        cx.simulate_keystrokes(window, "tab");
        cx.run_until_parked();
    }
    let risky = |cx: &mut TestAppContext| {
        cx.simulate_keystrokes(window, "enter");
        cx.run_until_parked();
        wait_until(cx, |cx| shows(cx, window, "chat-option-mode-default"));
        cx.simulate_keystrokes(window, "down");
        cx.run_until_parked();
        assert_eq!(
            focused_name(cx, window).as_deref(),
            Some("chat-option-mode-bypassPermissions")
        );
        cx.simulate_keystrokes(window, "enter");
        cx.run_until_parked();
        wait_until(cx, |cx| dialog(cx, window));
    };
    risky(cx);
    cx.dispatch_action(window, gpui_kit::base::actions::Cancel);
    wait_until(cx, |cx| !dialog(cx, window));
    assert_eq!(
        focused_name(cx, window).as_deref(),
        Some("chat-option-mode"),
        "a cancelled confirmation hands the keyboard back to the chip"
    );

    risky(cx);
    cx.dispatch_action(
        window,
        gpui_kit::base::actions::Confirm { secondary: false },
    );
    wait_until(cx, |cx| !dialog(cx, window));
    wait_until(cx, |cx| {
        value_of(cx, window, "chat-note").is_some_and(|text| text.contains("Could not change Mode"))
    });
    assert_eq!(
        focused_name(cx, window).as_deref(),
        Some("chat-option-mode"),
        "a confirmed pick hands the keyboard back to the chip"
    );
}

// The card belongs to its chip: a stopped agent takes the chip, so the card goes with it and the
// draft takes the keyboard back instead of leaving a row no trigger opened.
#[gpui::test]
fn stopping_the_agent_closes_the_mode_card(cx: &mut TestAppContext) {
    let (kagan, window, _data) =
        show_running_chat(cx, vec![mode("auto", &[("auto", "Auto"), ("ask", "Ask")])]);
    wait_until(cx, |cx| shows(cx, window, "chat-option-mode"));
    click(cx, window, "chat-prompt");
    for _ in 0..2 {
        cx.simulate_keystrokes(window, "tab");
        cx.run_until_parked();
    }
    cx.simulate_keystrokes(window, "enter");
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "chat-mode-menu"));
    let id = cx
        .update(|cx| kagan.read(cx).shown_thread(cx))
        .expect("a shown thread");
    let task = cx.update(|cx| Workspace::dispatch(Op::Thread(ThreadOp::Stop { id }), cx));
    cx.foreground_executor().block_test(task).unwrap();
    cx.run_until_parked();
    wait_until(cx, |cx| !shows(cx, window, "chat-mode-menu"));
    assert_eq!(
        focused_name(cx, window).as_deref(),
        Some("chat-prompt"),
        "the draft did not take the keyboard back"
    );
}

// The card stays inside the window and follows the row it focuses: an agent may advertise more
// modes than fit, and a row the keyboard reaches must be the row a person can see.
#[gpui::test]
fn the_mode_card_stops_at_its_height_and_follows_the_keyboard(cx: &mut TestAppContext) {
    let values: Vec<(String, String)> = (0..18)
        .map(|index| (format!("m{index}"), format!("Mode {index}")))
        .collect();
    let values: Vec<(&str, &str)> = values
        .iter()
        .map(|(value, name)| (value.as_str(), name.as_str()))
        .collect();
    let (_kagan, window, _data) = show_running_chat(cx, vec![mode("m17", &values)]);
    wait_until(cx, |cx| shows(cx, window, "chat-option-mode"));
    click(cx, window, "chat-prompt");
    for _ in 0..2 {
        cx.simulate_keystrokes(window, "tab");
        cx.run_until_parked();
    }
    cx.simulate_keystrokes(window, "enter");
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "chat-option-mode-m17"));
    let card = bounds_of(cx, window, "chat-mode-menu");
    assert!(
        f32::from(card.size.height) <= 320.5,
        "the card stops at its height: {}",
        f32::from(card.size.height)
    );
    let in_view =
        |row: gpui::Bounds<gpui::Pixels>| row.top() >= card.top() && row.bottom() <= card.bottom();
    assert_eq!(
        focused_name(cx, window).as_deref(),
        Some("chat-option-mode-m17"),
        "the card opens on the value in force"
    );
    assert!(
        in_view(bounds_of(cx, window, "chat-option-mode-m17")),
        "the value in force is in view"
    );
    for _ in 0..17 {
        cx.simulate_keystrokes(window, "up");
        cx.run_until_parked();
    }
    assert_eq!(
        focused_name(cx, window).as_deref(),
        Some("chat-option-mode-m0")
    );
    assert!(
        in_view(bounds_of(cx, window, "chat-option-mode-m0")),
        "the row the keyboard lands on is in view"
    );
}

// The row that opened the picker is gone while the system dialog is up, so the files land back on
// the box where the person writes the message they just added them to.
#[gpui::test]
fn the_attach_pick_hands_the_keyboard_back_to_the_box(cx: &mut TestAppContext) {
    let (_kagan, window, data) = show_running_chat(cx, Vec::new());
    let file = data.path().join("notes.md");
    std::fs::write(&file, "worktree\n").unwrap();
    wait_until(cx, |cx| shows(cx, window, "chat-prompt"));
    click(cx, window, "chat-attach");
    wait_until(cx, |cx| shows(cx, window, "chat-attach-files"));
    assert_eq!(focused_of(cx, window, "chat-attach-files"), Some(true));
    cx.simulate_keystrokes(window, "enter");
    cx.run_until_parked();
    assert!(
        cx.did_prompt_for_paths(),
        "Enter on the row opens the picker"
    );
    assert!(!shows(cx, window, "chat-attach-files"));
    cx.simulate_path_prompt_response(move |_| Some(vec![file.clone()]));
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "chat-attach-item-0"));
    assert_eq!(
        focused_of(cx, window, "chat-prompt"),
        Some(true),
        "the pick hands the keyboard back to the box"
    );
}

// The composer's four menu doors wear one shell, each at its own width and row height.
#[gpui::test]
fn the_composer_menus_share_one_shell_at_their_own_widths(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_running_chat(
        cx,
        vec![
            offers(vec![
                mode("manual", &[("manual", "Manual"), ("plan", "Plan")]),
                described_model("opus", SEARCHABLE_MODELS),
            ]),
            commands(),
        ],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-prompt"));
    click(cx, window, "chat-attach");
    wait_until(cx, |cx| shows(cx, window, "chat-attach-files"));
    assert_eq!(
        bounds_of(cx, window, "chat-attach-menu").size.width,
        px(320.),
        "the + card is 320 wide"
    );
    assert_eq!(
        bounds_of(cx, window, "chat-attach-files").size.height,
        px(44.),
        "the + row is a name over its description"
    );
    let name = bounds_of(cx, window, "chat-attach-files-name");
    let note = bounds_of(cx, window, "chat-attach-files-note");
    assert!(
        f32::from(name.left() - note.left()).abs() < 0.5,
        "the description starts on the name's left edge: {note:?} against {name:?}"
    );
    assert!(
        note.top() >= name.bottom(),
        "the description sits under the name"
    );
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();

    wait_until(cx, |cx| shows(cx, window, "chat-option-mode"));
    click(cx, window, "chat-option-mode");
    wait_until(cx, |cx| shows(cx, window, "chat-mode-menu"));
    assert_eq!(
        bounds_of(cx, window, "chat-mode-menu").size.width,
        px(320.),
        "the mode card is 320 wide"
    );
    assert_eq!(
        bounds_of(cx, window, "chat-option-mode-manual").size.height,
        px(44.),
        "a mode's name and description make a 44-point row"
    );
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();

    click(cx, window, "chat-model-chip");
    wait_until(cx, |cx| shows(cx, window, "chat-option-row-model-opus"));
    let column = bounds_of(cx, window, "chat-column").size.width;
    assert_eq!(
        bounds_of(cx, window, "chat-option-overlay").size.width,
        column.min(px(480.)),
        "the model card is 480 or the column"
    );
    assert_eq!(
        bounds_of(cx, window, "chat-option-row-model-opus")
            .size
            .height,
        px(44.),
        "a name and its description make a 44-point row"
    );
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();

    click(cx, window, "chat-prompt");
    cx.simulate_input(window, "/");
    wait_until(cx, |cx| shows(cx, window, "chat-command-row-compact"));
    assert_eq!(
        bounds_of(cx, window, "chat-picker-overlay").size.width,
        bounds_of(cx, window, "chat-box").size.width,
        "the / list is the box's width"
    );
    assert_eq!(
        bounds_of(cx, window, "chat-command-row-compact")
            .size
            .height,
        px(28.),
        "the / list's row is one line"
    );
}

#[gpui::test]
fn the_mode_menu_opens_above_the_chip(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_running_chat(
        cx,
        vec![mode("default", &[("default", "Manual"), ("plan", "Plan")])],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-option-mode"));
    click(cx, window, "chat-option-mode");
    wait_until(cx, |cx| shows(cx, window, "chat-option-mode-plan"));
    let bounds = |cx: &mut TestAppContext, id: &str| {
        cx.update_window(window, |_, window, _| {
            crate::ui_registry::find(window, &ElementId::Name(id.into()))
                .map(|element| element.bounds)
        })
        .unwrap()
        .unwrap_or_else(|| panic!("{id}"))
    };
    let last = bounds(cx, "chat-option-mode-plan");
    let chip = bounds(cx, "chat-option-mode");
    assert!(
        !last.intersects(&chip),
        "the menu clears its trigger: {last:?} against {chip:?}"
    );
    assert!(
        last.bottom() <= chip.top(),
        "the menu's bottom edge is at the chip's top: {last:?} against {chip:?}"
    );
}

#[gpui::test]
fn the_search_overlay_keeps_its_field_and_rows_on_one_left_edge(cx: &mut TestAppContext) {
    let (_kagan, window, _data) =
        show_running_chat(cx, vec![described_model("opus", SEARCHABLE_MODELS)]);
    wait_until(cx, |cx| shows(cx, window, "chat-model-chip"));
    click(cx, window, "chat-model-chip");
    wait_until(cx, |cx| shows(cx, window, "chat-option-row-model-opus"));
    let field = bounds_of(cx, window, "chat-option-search");
    let row = bounds_of(cx, window, "chat-option-row-model-opus");
    assert!(
        f32::from(field.left() - row.left()).abs() < 0.5,
        "the field {field:?} and the row {row:?} share one left edge"
    );
    cx.simulate_input(window, "op");
    wait_until(cx, |cx| shows(cx, window, "chat-option-count"));
    let count = bounds_of(cx, window, "chat-option-count");
    assert!(
        f32::from(count.left() - row.left()).abs() < 0.5,
        "the count line {count:?} and the row {row:?} share one left edge"
    );
}

#[gpui::test]
fn the_search_overlay_leaves_a_gap_under_its_field(cx: &mut TestAppContext) {
    let (_kagan, window, _data) =
        show_running_chat(cx, vec![described_model("opus", SEARCHABLE_MODELS)]);
    wait_until(cx, |cx| shows(cx, window, "chat-model-chip"));
    click(cx, window, "chat-model-chip");
    wait_until(cx, |cx| shows(cx, window, "chat-option-row-model-opus"));
    let field = bounds_of(cx, window, "chat-option-search");
    let row = bounds_of(cx, window, "chat-option-row-model-default");
    assert!(
        f32::from(row.top() - field.bottom()) >= 8.,
        "the first row clears the field by {}",
        f32::from(row.top() - field.bottom())
    );
}

#[gpui::test]
fn the_search_overlay_insets_a_rows_text(cx: &mut TestAppContext) {
    let (_kagan, window, _data) =
        show_running_chat(cx, vec![described_model("opus", SEARCHABLE_MODELS)]);
    wait_until(cx, |cx| shows(cx, window, "chat-model-chip"));
    click(cx, window, "chat-model-chip");
    wait_until(cx, |cx| {
        shows(cx, window, "chat-option-row-model-default-text")
    });
    let row = bounds_of(cx, window, "chat-option-row-model-default");
    let text = bounds_of(cx, window, "chat-option-row-model-default-text");
    assert!(
        f32::from(text.top() - row.top()) >= 2.,
        "the row insets its text: {text:?} in {row:?}"
    );
}

#[gpui::test]
fn a_risky_mode_asks_once_and_cancel_keeps_it(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_running_chat(
        cx,
        vec![mode(
            "default",
            &[
                ("default", "Manual"),
                ("bypassPermissions", "Bypass permissions"),
            ],
        )],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-option-mode"));
    click(cx, window, "chat-option-mode");
    wait_until(cx, |cx| {
        shows(cx, window, "chat-option-mode-bypassPermissions")
    });
    click(cx, window, "chat-option-mode-bypassPermissions");
    wait_until(cx, |cx| dialog(cx, window));
    assert!(
        !shows(cx, window, "chat-note"),
        "a risky mode reaches the agent only after the person confirms"
    );
    cx.dispatch_action(window, gpui_kit::base::actions::Cancel);
    wait_until(cx, |cx| !dialog(cx, window));
    assert!(!shows(cx, window, "chat-note"), "cancel dispatches nothing");
    assert_eq!(
        value_of(cx, window, "chat-option-mode").as_deref(),
        Some("Manual")
    );

    click(cx, window, "chat-option-mode");
    wait_until(cx, |cx| {
        shows(cx, window, "chat-option-mode-bypassPermissions")
    });
    click(cx, window, "chat-option-mode-bypassPermissions");
    wait_until(cx, |cx| dialog(cx, window));
    cx.dispatch_action(
        window,
        gpui_kit::base::actions::Confirm { secondary: false },
    );
    wait_until(cx, |cx| shows(cx, window, "chat-note"));
    assert!(
        value_of(cx, window, "chat-note").is_some_and(|text| text
            .contains("Could not change Mode")
            && text.contains("not running")),
        "the confirmed mode is the one the agent is asked for"
    );
}

fn dialog(cx: &mut TestAppContext, window: AnyWindowHandle) -> bool {
    cx.update_window(window, |_, window, cx| window.has_active_dialog(cx))
        .unwrap()
}

#[gpui::test]
fn the_chip_names_the_mode_the_agent_runs_in(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_running_chat(
        cx,
        vec![mode(
            "default",
            &[
                ("default", "Manual"),
                ("bypassPermissions", "Bypass permissions"),
            ],
        )],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-option-mode"));
    assert_eq!(
        value_of(cx, window, "chat-option-mode").as_deref(),
        Some("Manual"),
        "the chip says the agent's own word"
    );
    click(cx, window, "chat-option-mode");
    wait_until(cx, |cx| shows(cx, window, "chat-option-mode-default"));
    assert_eq!(
        selected_of(cx, window, "chat-option-mode-default"),
        Some(true),
        "the menu marks the mode in force"
    );
    assert_eq!(
        selected_of(cx, window, "chat-option-mode-bypassPermissions"),
        Some(false)
    );
    assert!(
        shows(cx, window, "chat-option-mode-bypassPermissions-risk"),
        "a mode that asks nothing carries the warning mark"
    );
}

#[gpui::test]
fn a_stopped_chat_offers_no_mode_chip(cx: &mut TestAppContext) {
    let (_kagan, window, _data) =
        show_chat_with(cx, vec![mode("default", &[("default", "Manual")])]);
    wait_until(cx, |cx| shows(cx, window, "chat-prompt"));
    assert!(
        !shows(cx, window, "chat-option-mode") && !shows(cx, window, "chat-model-chip"),
        "the chip belongs to a running agent"
    );
}

#[gpui::test]
fn an_open_question_takes_the_chip_with_the_box(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let id = seed_running_thread(data.path(), vec![mode("default", &[("default", "Manual")])]);
    let store = kg_store::Store::open(data.path().join("kagan.sqlite3")).unwrap();
    store
        .put_pending_interaction(&PendingInteraction {
            id: PendingInteractionId("ask_mode".into()),
            thread_id: id.clone(),
            title: "Bash wants to run the tests".into(),
            options: vec![InteractionOption {
                id: "allow".into(),
                label: "Allow once".into(),
                description: None,
                role: Some(OptionRole::Primary),
            }],
            fields: None,
            detail: None,
            other: false,
            created_at: Timestamp(3),
        })
        .unwrap();
    drop(store);
    reveal(cx, window, &id);
    wait_until(cx, |cx| shows(cx, window, "chat-approval-ask_mode"));
    assert!(
        !shows(cx, window, "chat-option-mode") && !shows(cx, window, "chat-model-chip"),
        "the card takes the box's place, so the box's chip goes with it"
    );
    let _ = kagan;
}

#[gpui::test]
fn choosing_another_mode_sends_it_and_a_refusal_stays_in_the_box(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_running_chat(
        cx,
        vec![mode("default", &[("default", "Manual"), ("plan", "Plan")])],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-option-mode"));
    click(cx, window, "chat-option-mode");
    wait_until(cx, |cx| shows(cx, window, "chat-option-mode-plan"));
    click(cx, window, "chat-option-mode-plan");
    wait_until(cx, |cx| shows(cx, window, "chat-note"));
    assert!(
        value_of(cx, window, "chat-note").is_some_and(|text| text
            .contains("Could not change Mode")
            && text.contains("not running")),
        "a thread with no running agent says why the mode did not change"
    );
}

#[gpui::test]
fn choosing_a_model_names_it_in_the_refusal(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_running_chat(
        cx,
        vec![offers(vec![
            mode("default", &[("default", "Manual")]),
            model("sonnet", &[("sonnet", "Sonnet 5.5"), ("opus", "Opus 5.5")]),
        ])],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-model-chip"));
    click(cx, window, "chat-model-chip");
    wait_until(cx, |cx| shows(cx, window, "chat-option-row-model-opus"));
    click(cx, window, "chat-option-row-model-opus");
    wait_until(cx, |cx| shows(cx, window, "chat-note"));
    assert!(
        value_of(cx, window, "chat-note")
            .is_some_and(|text| text.contains("Could not change Model to Opus 5.5")),
        "the refusal names the option and the value the person chose, not the mode"
    );
}

fn height_of(cx: &mut TestAppContext, window: AnyWindowHandle, name: &str) -> f32 {
    bounds_of(cx, window, name).size.height.as_f32()
}

// A chat whose box takes typing, drawn on its own so the box has the window's keyboard.
fn typing_chat(
    cx: &mut TestAppContext,
) -> (
    Entity<crate::kagan::chat::ChatView>,
    AnyWindowHandle,
    tempfile::TempDir,
) {
    let (kagan, _window, data) = open(cx);
    let id = run_shell(cx);
    let handle = cx.add_window(|window, cx| {
        crate::kagan::chat::ChatView::new(
            id.clone(),
            kagan.downgrade(),
            crate::kagan::chat::Place::Center,
            window,
            cx,
        )
    });
    let chat = handle.root(cx).unwrap();
    let window: AnyWindowHandle = handle.into();
    wait_until(cx, |cx| shows(cx, window, "chat-prompt"));
    (chat, window, data)
}

#[gpui::test]
fn an_empty_box_is_one_line_and_a_draft_stops_at_six(cx: &mut TestAppContext) {
    let (chat, window, _data) = typing_chat(cx);
    let set = |cx: &mut TestAppContext, text: &str| {
        cx.update_window(window, |_, window, cx| {
            chat.update(cx, |chat, cx| chat.set_draft(text.into(), window, cx));
        })
        .unwrap();
        cx.run_until_parked();
    };

    let empty = height_of(cx, window, "chat-prompt");
    let boxed = height_of(cx, window, "chat-box");
    assert!(
        empty < 34.,
        "an empty box is one input line, not two: {empty}"
    );
    assert!(
        (72. ..96.).contains(&boxed),
        "one line and its bar make a box of about 82: {boxed}"
    );

    set(cx, "one line");
    wait_until(cx, |cx| {
        value_of(cx, window, "chat-prompt").as_deref() == Some("one line")
    });
    assert_eq!(
        height_of(cx, window, "chat-prompt"),
        empty,
        "one line does not grow the box"
    );

    let lines = |count: usize| {
        (1..=count)
            .map(|line| format!("line {line}"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    set(cx, &lines(6));
    wait_until(cx, |cx| {
        value_of(cx, window, "chat-prompt").is_some_and(|text| text.lines().count() == 6)
    });
    let six = height_of(cx, window, "chat-prompt");
    assert!(six > empty, "six lines are taller than one: {six}");

    set(cx, &lines(7));
    wait_until(cx, |cx| {
        value_of(cx, window, "chat-prompt").is_some_and(|text| text.lines().count() == 7)
    });
    assert_eq!(
        height_of(cx, window, "chat-prompt"),
        six,
        "the seventh line scrolls: the box stops at six"
    );
}

#[gpui::test]
fn a_new_row_grows_the_transcript_and_keeps_the_reading_position(cx: &mut TestAppContext) {
    let (kagan, _window, data) = open(cx);
    let id = seed_acp_thread(data.path());
    let handle = cx.add_window(|window, cx| {
        crate::kagan::chat::ChatView::new(
            id.clone(),
            kagan.downgrade(),
            crate::kagan::chat::Place::Center,
            window,
            cx,
        )
    });
    let chat = handle.root(cx).unwrap();
    let window: AnyWindowHandle = handle.into();
    cx.run_until_parked();
    let state = |cx: &mut TestAppContext| {
        let chat = chat.clone();
        cx.update(|cx| chat.read(cx).scroller_state(cx))
    };
    assert_eq!(state(cx).0, 0, "nothing said yet");

    // A message id per answer, so the log keeps one row each instead of one growing block.
    let row = |seq: u64| Event {
        thread_id: id.clone(),
        seq,
        at: Timestamp(2),
        kind: EventKind::Message {
            role: Role::Agent,
            text: format!("answer {seq}"),
            message_id: Some(format!("m{seq}")),
            attachments: Vec::new(),
        },
    };
    for seq in 1..=60 {
        emit(cx, row(seq));
    }
    wait_until(cx, |cx| state(cx).0 == 60);
    let (count, _, scrolled) = state(cx);
    assert_eq!(count, 60);
    assert!(!scrolled, "the transcript follows its tail");

    cx.update_window(window, |_, window, cx| {
        crate::ui_dispatch::scroll_within(
            window,
            &ElementId::Name("chat-message-60".into()),
            None,
            gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(600.))),
            cx,
        )
        .expect("the transcript scrolls");
    })
    .unwrap();
    wait_until(cx, |cx| state(cx).2);
    let (_, top, _) = state(cx);
    assert!(top < 60, "the indicator shows a row above the last: {top}");

    emit(cx, row(61));
    wait_until(cx, |cx| state(cx).0 == 61);
    let (count, moved, scrolled) = state(cx);
    assert_eq!(count, 61, "a new row is a new row for the scroller");
    assert!(scrolled, "a reader away from the tail stays off it");
    assert!(
        moved <= top + 1,
        "the reading position holds: {moved} after {top}"
    );
}

#[gpui::test]
fn the_one_chip_names_the_model_and_its_effort(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_running_chat(
        cx,
        vec![offers(vec![
            mode("default", &[("default", "Manual"), ("plan", "Plan")]),
            model("opus", &[("opus", "Opus 5.5"), ("sonnet", "Sonnet 5.5")]),
            effort("high", &[("low", "Low"), ("high", "High")]),
        ])],
    );
    wait_until(cx, |cx| {
        shows(cx, window, "chat-option-mode") && shows(cx, window, "chat-model-chip")
    });
    assert_eq!(
        value_of(cx, window, "chat-model-chip").as_deref(),
        Some("Opus 5.5 High"),
        "the chip shows the model and, after it, the effort"
    );
    assert_eq!(
        label(cx, window, "chat-model-chip"),
        "Model: Opus 5.5, Effort: High",
        "the name says which group each word belongs to"
    );
    assert!(
        !shows(cx, window, "chat-option-model") && !shows(cx, window, "chat-option-thought_level"),
        "one chip replaces the model and effort chips"
    );
    let (mode_x, _) = span(cx, window, "chat-option-mode").expect("the mode chip");
    let (chip_x, _) = span(cx, window, "chat-model-chip").expect("the model chip");
    assert!(
        mode_x < chip_x,
        "the mode stays left of the chip: {mode_x} {chip_x}"
    );
}

// A thread longer than one page keeps its picker: the options event fell off the newest page,
// yet the chips read the latest the agent offered.
#[gpui::test]
fn a_long_thread_keeps_its_model_chip(cx: &mut TestAppContext) {
    let mut events = vec![offers(vec![
        mode("default", &[("default", "Manual"), ("plan", "Plan")]),
        model("opus", &[("opus", "Opus 5.5"), ("sonnet", "Sonnet 5.5")]),
        effort("high", &[("low", "Low"), ("high", "High")]),
    ])];
    events.extend(turns(150));
    let (_kagan, window, _data) = show_running_chat(cx, events);
    wait_until(cx, |cx| shows(cx, window, "chat-message-301"));
    assert!(
        shows(cx, window, "chat-option-mode") && shows(cx, window, "chat-model-chip"),
        "the newest page holds no options event, yet the chips read thread-global state"
    );
    assert_eq!(
        value_of(cx, window, "chat-model-chip").as_deref(),
        Some("Opus 5.5 High"),
        "the chip shows the model and, after it, the effort"
    );
}

#[gpui::test]
fn a_long_thread_keeps_its_command_list(cx: &mut TestAppContext) {
    let mut events = vec![commands()];
    events.extend(turns(150));
    let (_kagan, window, _data) = show_running_chat(cx, events);
    wait_until(cx, |cx| shows(cx, window, "chat-message-301"));
    ui(
        cx,
        UiOp::Type {
            text: "/".into(),
            window: 0,
        },
    );
    wait_until(cx, |cx| shows(cx, window, "chat-command-row-compact"));
    assert!(
        shows(cx, window, "chat-command-row-review"),
        "the newest page holds no commands event, yet the list reads thread-global state"
    );
}

#[gpui::test]
fn an_explicit_empty_options_clear_is_not_resurrected(cx: &mut TestAppContext) {
    let mut events = vec![offers(vec![model(
        "opus",
        &[("opus", "Opus 5.5"), ("sonnet", "Sonnet 5.5")],
    )])];
    events.extend(turns(150));
    let (kagan, window, _data) = show_running_chat(cx, events);
    wait_until(cx, |cx| shows(cx, window, "chat-model-chip"));
    emit(
        cx,
        Event {
            thread_id: ThreadId("thr_chat".into()),
            seq: 302,
            at: Timestamp(2),
            kind: EventKind::Options {
                options: Vec::new(),
            },
        },
    );
    wait_until(cx, |cx| !shows(cx, window, "chat-model-chip"));
    scroll_back_to(cx, &kagan, window, 300);
    wait_until(cx, |cx| shows(cx, window, "chat-message-2"));
    assert!(
        !shows(cx, window, "chat-model-chip"),
        "the scroll over the older options event must not resurrect the chip"
    );
}

#[gpui::test]
fn an_unknown_group_gets_its_own_section_in_the_popover(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_running_chat(
        cx,
        vec![offers(vec![
            model("opus", &[("opus", "Opus 5.5"), ("sonnet", "Sonnet 5.5")]),
            group(
                "speed",
                "Speed",
                "fast",
                &[("slow", "Slow"), ("fast", "Fast"), ("turbo", "Turbo")],
            ),
        ])],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-model-chip"));
    assert!(
        !shows(cx, window, "chat-option-speed"),
        "a group never becomes a chip of its own"
    );
    click(cx, window, "chat-model-chip");
    wait_until(cx, |cx| shows(cx, window, "chat-group-speed-title"));
    assert_eq!(label(cx, window, "chat-group-speed-title"), "Speed");
    assert_eq!(
        selected_of(cx, window, "chat-group-speed-fast"),
        Some(true),
        "the value in force is marked"
    );
    assert!(
        shows(cx, window, "chat-group-speed-turbo"),
        "every value the agent offered is in the section"
    );
}

#[gpui::test]
fn picking_an_effort_sends_it_and_leaves_the_popover_open(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_running_chat(
        cx,
        vec![offers(vec![
            model("opus", &[("opus", "Opus 5.5")]),
            effort("high", &[("low", "Low"), ("high", "High")]),
        ])],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-model-chip"));
    click(cx, window, "chat-model-chip");
    wait_until(cx, |cx| shows(cx, window, "chat-group-thought_level-low"));
    click(cx, window, "chat-group-thought_level-low");
    wait_until(cx, |cx| {
        value_of(cx, window, "chat-note")
            .is_some_and(|text| text.contains("Could not change Effort to Low"))
    });
    assert!(
        shows(cx, window, "chat-option-overlay"),
        "changing one group leaves the popover open for the next"
    );
}

#[gpui::test]
fn kg_ui_opens_the_chip_and_picks_a_model(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_running_chat(
        cx,
        vec![model(
            "opus",
            &[("opus", "Opus 5.5"), ("sonnet", "Sonnet 5.5")],
        )],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-model-chip"));
    assert_eq!(
        click_through_driver(cx, window, "chat-model-chip", None),
        Ok(())
    );
    wait_until(cx, |cx| shows(cx, window, "chat-option-row-model-sonnet"));
    assert_eq!(
        click_through_driver(cx, window, "chat-option-row-model-sonnet", None),
        Ok(())
    );
    wait_until(cx, |cx| {
        value_of(cx, window, "chat-note")
            .is_some_and(|text| text.contains("Could not change Model to Sonnet 5.5"))
    });
}

#[gpui::test]
fn the_popover_searches_the_models_and_a_pick_closes_it(cx: &mut TestAppContext) {
    let models: Vec<(String, String)> = (0..82)
        .map(|index| (format!("m{index}"), format!("Model {index}")))
        .collect();
    let offered: Vec<(&str, &str)> = models
        .iter()
        .map(|(value, name)| (value.as_str(), name.as_str()))
        .collect();
    let (_kagan, window, _data) = show_running_chat(cx, vec![model("m0", &offered)]);
    wait_until(cx, |cx| shows(cx, window, "chat-model-chip"));
    click(cx, window, "chat-model-chip");
    wait_until(cx, |cx| shows(cx, window, "chat-option-overlay"));
    assert!(
        shows(cx, window, "chat-option-row-model-m0")
            && shows(cx, window, "chat-option-row-model-m1"),
        "the popover lists the group from its first values"
    );
    let popover = bounds_of(cx, window, "chat-option-overlay");
    let chip = bounds_of(cx, window, "chat-model-chip");
    assert!(
        popover.bottom() <= chip.top(),
        "the popover opens above the chip: {popover:?} against {chip:?}"
    );

    // The search field has the keyboard when the overlay opens.
    cx.simulate_input(window, "Model 7");
    cx.run_until_parked();
    wait_until(cx, |cx| {
        shows(cx, window, "chat-option-row-model-m7")
            && !shows(cx, window, "chat-option-row-model-m1")
    });
    assert_eq!(
        value_of(cx, window, "chat-option-count").as_deref(),
        Some("11 of 82"),
        "the count says what the query left"
    );

    // Enter picks the first match through the same path the menu uses.
    cx.simulate_keystrokes(window, "enter");
    cx.run_until_parked();
    wait_until(cx, |cx| {
        value_of(cx, window, "chat-note")
            .is_some_and(|text| text.contains("Could not change Model"))
    });
    assert!(
        !shows(cx, window, "chat-option-overlay"),
        "a pick closes it"
    );

    // Escape closes without picking and gives the keyboard back to the draft.
    click(cx, window, "chat-model-chip");
    wait_until(cx, |cx| shows(cx, window, "chat-option-overlay"));
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
    wait_until(cx, |cx| !shows(cx, window, "chat-option-overlay"));
    assert_eq!(focused_of(cx, window, "chat-prompt"), Some(true));
}

#[gpui::test]
fn a_short_model_list_opens_the_same_popover(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_running_chat(
        cx,
        vec![model(
            "opus",
            &[("opus", "Opus 5.5"), ("sonnet", "Sonnet 5.5")],
        )],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-model-chip"));
    click(cx, window, "chat-model-chip");
    wait_until(cx, |cx| shows(cx, window, "chat-option-row-model-sonnet"));
    assert!(
        shows(cx, window, "chat-option-overlay"),
        "a short list opens the one popover too"
    );
    assert!(
        !shows(cx, window, "chat-option-fade"),
        "a list the cap holds whole has no cut row to fade"
    );
}

// A press of Down moves the cursor; the row it moved to must come onto the screen with it, or the
// next Enter picks a model the person never saw.
#[gpui::test]
fn the_arrow_keys_keep_the_row_they_move_to_on_screen(cx: &mut TestAppContext) {
    let (_kagan, window, _data) =
        show_running_chat(cx, vec![described_model("default", SEARCHABLE_MODELS)]);
    wait_until(cx, |cx| shows(cx, window, "chat-model-chip"));
    click(cx, window, "chat-model-chip");
    wait_until(cx, |cx| shows(cx, window, "chat-option-overlay"));
    let list = bounds_of(cx, window, "chat-option-list");
    let flint = bounds_of(cx, window, "chat-option-row-model-flint");
    assert!(
        flint.bottom() > list.bottom(),
        "the last row starts under the cap: {flint:?} in {list:?}"
    );
    assert!(
        shows(cx, window, "chat-option-fade"),
        "a row the cap cuts fades instead of ending as a whole line"
    );
    for _ in 0..SEARCHABLE_MODELS.len() {
        cx.simulate_keystrokes(window, "down");
        cx.run_until_parked();
    }
    wait_until(cx, |cx| {
        let list = bounds_of(cx, window, "chat-option-list");
        let flint = bounds_of(cx, window, "chat-option-row-model-flint");
        flint.top() >= list.top() && flint.bottom() <= list.bottom() + gpui::px(1.)
    });
}

// The chip names one model, so the list the popover opens with has to show that model's check.
#[gpui::test]
fn the_popover_opens_on_the_model_in_force(cx: &mut TestAppContext) {
    let models: Vec<(String, String)> = (0..40)
        .map(|index| (format!("m{index}"), format!("Model {index}")))
        .collect();
    let offered: Vec<(&str, &str)> = models
        .iter()
        .map(|(value, name)| (value.as_str(), name.as_str()))
        .collect();
    let (_kagan, window, _data) = show_running_chat(cx, vec![model("m20", &offered)]);
    wait_until(cx, |cx| shows(cx, window, "chat-model-chip"));
    click(cx, window, "chat-model-chip");
    wait_until(cx, |cx| shows(cx, window, "chat-option-row-model-m20"));
    wait_until(cx, |cx| {
        let list = bounds_of(cx, window, "chat-option-list");
        let row = bounds_of(cx, window, "chat-option-row-model-m20");
        row.top() >= list.top() && row.bottom() <= list.bottom() + gpui::px(1.)
    });
}

// A list of four models is the size claude and codex offer, so it gets the same still field as a
// list of forty: the list keeps the height it opened with while a query narrows it.
#[gpui::test]
fn a_short_model_list_keeps_its_height_while_the_person_types(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_running_chat(
        cx,
        vec![described_model("default", &SEARCHABLE_MODELS[..4])],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-model-chip"));
    click(cx, window, "chat-model-chip");
    wait_until(cx, |cx| shows(cx, window, "chat-option-overlay"));
    let list_before = bounds_of(cx, window, "chat-option-list").size.height;
    cx.simulate_input(window, "f");
    wait_until(cx, |cx| shows(cx, window, "chat-option-count"));
    let before = bounds_of(cx, window, "chat-option-search").top();
    cx.simulate_input(window, "able");
    wait_until(cx, |cx| {
        shows(cx, window, "chat-option-row-model-fable")
            && !shows(cx, window, "chat-option-row-model-opus")
    });
    let after = bounds_of(cx, window, "chat-option-search").top();
    assert!(
        f32::from(before - after).abs() < 0.5,
        "the field stays put once the count line is drawn: {before} then {after}"
    );
    assert_eq!(
        bounds_of(cx, window, "chat-option-list").size.height,
        list_before,
        "the list keeps the height it opened with"
    );
}

// A row with a description is taller than a bare one, so a list of seven described models runs
// past the cap even though seven bare rows fit: its cut row has to fade like a longer list's.
#[gpui::test]
fn a_list_taller_than_its_cap_fades_the_row_it_cuts(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_running_chat(
        cx,
        vec![described_model("default", &SEARCHABLE_MODELS[..7])],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-model-chip"));
    click(cx, window, "chat-model-chip");
    wait_until(cx, |cx| shows(cx, window, "chat-option-overlay"));
    wait_until(cx, |cx| shows(cx, window, "chat-option-fade"));
    let list = bounds_of(cx, window, "chat-option-list");
    let fifth = bounds_of(cx, window, "chat-option-row-model-haiku");
    let sixth = bounds_of(cx, window, "chat-option-row-model-deepseek");
    assert!(
        fifth.bottom() <= list.bottom() + gpui::px(1.),
        "the fifth row is whole inside the cap: {fifth:?} in {list:?}"
    );
    assert!(
        sixth.bottom() > list.bottom(),
        "the sixth row starts under the cap: {sixth:?} in {list:?}"
    );
}

// At the end of the list nothing is cut below it, so only the top edge fades; a bottom fade there
// would dim the very row the person picked.
#[gpui::test]
fn only_the_edge_that_cuts_a_row_fades(cx: &mut TestAppContext) {
    let (_kagan, window, _data) =
        show_running_chat(cx, vec![described_model("default", SEARCHABLE_MODELS)]);
    wait_until(cx, |cx| shows(cx, window, "chat-model-chip"));
    click(cx, window, "chat-model-chip");
    wait_until(cx, |cx| shows(cx, window, "chat-option-fade"));
    for _ in 0..SEARCHABLE_MODELS.len() {
        cx.simulate_keystrokes(window, "down");
        cx.run_until_parked();
    }
    wait_until(cx, |cx| {
        shows(cx, window, "chat-option-fade-top") && !shows(cx, window, "chat-option-fade")
    });
    let list = bounds_of(cx, window, "chat-option-list");
    let row = bounds_of(cx, window, "chat-option-row-model-flint");
    assert!(
        row.top() >= list.top() && row.bottom() <= list.bottom(),
        "the picked last row is whole: {row:?} in {list:?}"
    );
}

// A filter puts the cursor on the first match, so the list has to come with it: an Enter that
// picks a row the person cannot see is a wrong pick.
#[gpui::test]
fn a_filter_keeps_the_row_it_moves_the_cursor_to_on_screen(cx: &mut TestAppContext) {
    let models: Vec<(String, String)> = (0..40)
        .map(|index| (format!("m{index}"), format!("Model {index}")))
        .collect();
    let offered: Vec<(&str, &str)> = models
        .iter()
        .map(|(value, name)| (value.as_str(), name.as_str()))
        .collect();
    let (_kagan, window, _data) = show_running_chat(cx, vec![model("m0", &offered)]);
    wait_until(cx, |cx| shows(cx, window, "chat-model-chip"));
    click(cx, window, "chat-model-chip");
    wait_until(cx, |cx| shows(cx, window, "chat-option-overlay"));
    for _ in 0..39 {
        cx.simulate_keystrokes(window, "down");
        cx.run_until_parked();
    }
    cx.simulate_input(window, "Model 2");
    wait_until(cx, |cx| {
        let list = bounds_of(cx, window, "chat-option-list");
        let row = bounds_of(cx, window, "chat-option-row-model-m2");
        row.top() >= list.top() && row.bottom() <= list.bottom() + gpui::px(1.)
    });
}

// The card belongs to the composer's column, not to the chip the person clicked, so a narrow pane
// with the sidebar open never puts the card over the sidebar. The sidebar can open while the card
// is already up, and then the card has to follow the column it narrowed.
#[gpui::test]
fn the_popover_stays_inside_the_composer_column(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_running_chat(
        cx,
        vec![described_model("default", &SEARCHABLE_MODELS[..4])],
    );
    wait_until(cx, |cx| !shows(cx, window, "right-tab-bar"));
    wait_until(cx, |cx| shows(cx, window, "chat-model-chip"));
    cx.simulate_window_resize(window, gpui::size(gpui::px(1120.), gpui::px(720.)));
    cx.run_until_parked();
    click(cx, window, "chat-model-chip");
    wait_until(cx, |cx| shows(cx, window, "chat-option-overlay"));
    let column = bounds_of(cx, window, "chat-column");
    let overlay = bounds_of(cx, window, "chat-option-overlay");
    assert!(
        overlay.left() >= column.left() - gpui::px(1.)
            && overlay.right() <= column.right() + gpui::px(1.),
        "the card stays in the column: {overlay:?} in {column:?}"
    );
    // The right sidebar opens under the open card and takes a share of the column with it.
    let wide = column.size.width;
    cx.simulate_keystrokes(window, &chord("ToggleRightSidebar"));
    wait_until(cx, |cx| {
        let column = bounds_of(cx, window, "chat-column");
        let overlay = bounds_of(cx, window, "chat-option-overlay");
        column.size.width < wide
            && overlay.left() >= column.left() - gpui::px(1.)
            && overlay.right() <= column.right() + gpui::px(1.)
    });
}

// The mode is the one choice that must stay readable, so a long model in a narrow bar cuts the
// model's name, never the mode's word.
#[gpui::test]
fn the_mode_keeps_its_width_when_the_column_is_narrow(cx: &mut TestAppContext) {
    let long = "Opus 5.5 with 1M context and extended thinking at maximum depth";
    let (_kagan, window, _data) = show_running_chat(
        cx,
        vec![offers(vec![
            mode("default", &[("default", "Manual"), ("plan", "Plan")]),
            model(long, &[(long, long)]),
        ])],
    );
    wait_until(cx, |cx| {
        shows(cx, window, "chat-option-mode") && shows(cx, window, "chat-model-chip")
    });
    let wide = span(cx, window, "chat-option-mode")
        .expect("the mode chip")
        .1;
    cx.simulate_window_resize(window, gpui::size(gpui::px(528.), gpui::px(720.)));
    cx.run_until_parked();
    let narrow = span(cx, window, "chat-option-mode")
        .expect("the mode chip")
        .1;
    assert!(
        (wide - narrow).abs() < 1.,
        "the mode keeps its width: {wide} then {narrow}"
    );
    assert!(narrow > 80., "and it is the mode's own width: {narrow}");
}

// ACP puts no length on a mode's name, so a mode the agent words as a sentence must not take the
// bar: it truncates at its own ceiling and the chip and Send keep their room.
#[gpui::test]
fn a_long_mode_truncates_and_leaves_the_chip_and_send_in_the_bar(cx: &mut TestAppContext) {
    let long_mode = "Manual mode that always asks before every action and command";
    let long_model = "Opus 5.5 with 1M context and extended thinking at maximum depth";
    let (_kagan, window, _data) = show_running_chat(
        cx,
        vec![offers(vec![
            mode("default", &[("default", long_mode), ("plan", "Plan")]),
            model(long_model, &[(long_model, long_model)]),
        ])],
    );
    wait_until(cx, |cx| {
        shows(cx, window, "chat-option-mode") && shows(cx, window, "chat-model-chip")
    });
    for (width, height) in [(1120., 720.), (528., 720.)] {
        cx.simulate_window_resize(window, gpui::size(gpui::px(width), gpui::px(height)));
        cx.run_until_parked();
        let mode = span(cx, window, "chat-option-mode")
            .expect("the mode chip")
            .1;
        let send = bounds_of(cx, window, "chat-send");
        let box_ = bounds_of(cx, window, "chat-box");
        let chip = span(cx, window, "chat-model-chip")
            .expect("the model chip")
            .1;
        assert!(
            mode <= 221.,
            "the mode truncates at its ceiling in a {width} window: {mode}"
        );
        assert!(
            send.right() <= box_.right() + gpui::px(1.),
            "Send stays inside the box in a {width} window: {send:?} in {box_:?}"
        );
        assert!(chip > 0., "the chip keeps its room in a {width} window");
    }
    assert_eq!(
        label(cx, window, "chat-option-mode"),
        format!("Mode: {long_mode}"),
        "the truncation keeps the whole word in the control's name"
    );
}

// An Up press scrolls the other way, so the row it lands on is whole under the top edge and Enter
// takes that row: scrolling to the row the step left put the cursor above the list.
#[gpui::test]
fn the_up_keys_keep_the_row_they_move_to_on_screen(cx: &mut TestAppContext) {
    let models: Vec<(String, String, String)> = (0..40)
        .map(|index| {
            (
                format!("m{index}"),
                format!("Model {index}"),
                format!("Description number {index}"),
            )
        })
        .collect();
    let offered: Vec<(&str, &str, &str)> = models
        .iter()
        .map(|(value, name, description)| (value.as_str(), name.as_str(), description.as_str()))
        .collect();
    let (_kagan, window, _data) = show_running_chat(cx, vec![described_model("m20", &offered)]);
    wait_until(cx, |cx| shows(cx, window, "chat-model-chip"));
    click(cx, window, "chat-model-chip");
    wait_until(cx, |cx| shows(cx, window, "chat-option-row-model-m20"));
    for _ in 0..6 {
        cx.simulate_keystrokes(window, "up");
        cx.run_until_parked();
    }
    wait_until(cx, |cx| {
        let list = bounds_of(cx, window, "chat-option-list");
        let fade = bounds_of(cx, window, "chat-option-fade-top");
        let row = bounds_of(cx, window, "chat-option-row-model-m14");
        row.top() >= fade.bottom() && row.bottom() <= list.bottom() + gpui::px(1.)
    });
    cx.simulate_keystrokes(window, "enter");
    cx.run_until_parked();
    wait_until(cx, |cx| {
        value_of(cx, window, "chat-note")
            .is_some_and(|text| text.contains("Could not change Model to Model 14"))
    });
}

// The list comes to rest a row past the row it lands on, so the row the person opens it on is
// whole above the fade rather than dimmed under it.
#[gpui::test]
fn the_row_the_list_opens_on_is_never_the_one_the_fade_dims(cx: &mut TestAppContext) {
    let models: Vec<(String, String, String)> = (0..40)
        .map(|index| {
            (
                format!("m{index}"),
                format!("Model {index}"),
                format!("Description number {index}"),
            )
        })
        .collect();
    let offered: Vec<(&str, &str, &str)> = models
        .iter()
        .map(|(value, name, description)| (value.as_str(), name.as_str(), description.as_str()))
        .collect();
    let (_kagan, window, _data) = show_running_chat(cx, vec![described_model("m20", &offered)]);
    wait_until(cx, |cx| shows(cx, window, "chat-model-chip"));
    click(cx, window, "chat-model-chip");
    wait_until(cx, |cx| shows(cx, window, "chat-option-row-model-m20"));
    wait_until(cx, |cx| shows(cx, window, "chat-option-fade"));
    let list = bounds_of(cx, window, "chat-option-list");
    let row = bounds_of(cx, window, "chat-option-row-model-m20");
    let fade = bounds_of(cx, window, "chat-option-fade");
    assert!(
        row.top() >= list.top() && row.bottom() <= fade.top(),
        "the row the list opens on is whole above the fade: {row:?}, fade {fade:?} in {list:?}"
    );
}

// A row cuts its name and its description to the width the card gives it, so the whole of both is
// the row's hint and its tooltip.
#[gpui::test]
fn a_cut_model_row_keeps_its_whole_name_and_description_in_its_hint(cx: &mut TestAppContext) {
    let name = "Opus 5.5 with 1M context and extended thinking at maximum depth";
    let description = "The same model, with the whole repository and a longer think";
    let (_kagan, window, _data) = show_running_chat(
        cx,
        vec![described_model("long", &[("long", name, description)])],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-model-chip"));
    click(cx, window, "chat-model-chip");
    wait_until(cx, |cx| shows(cx, window, "chat-option-row-model-long"));
    assert_eq!(
        hint_of(cx, window, "chat-option-row-model-long").as_deref(),
        Some(format!("{name}. {description}").as_str()),
        "the cut row carries the whole name and its description"
    );
    assert_eq!(
        label(cx, window, "chat-option-row-model-long"),
        name,
        "and its own name stays the value's, not the description's"
    );
}

// The field is the thing the person is typing in, so nothing above or below it may change height
// under their eyes.
#[gpui::test]
fn the_search_field_holds_still_while_the_person_types(cx: &mut TestAppContext) {
    let (_kagan, window, _data) =
        show_running_chat(cx, vec![described_model("default", SEARCHABLE_MODELS)]);
    wait_until(cx, |cx| shows(cx, window, "chat-model-chip"));
    click(cx, window, "chat-model-chip");
    wait_until(cx, |cx| shows(cx, window, "chat-option-overlay"));
    assert!(
        !shows(cx, window, "chat-option-count"),
        "a count line appears only when a query narrows the list"
    );
    cx.simulate_input(window, "h");
    wait_until(cx, |cx| shows(cx, window, "chat-option-count"));
    let before = bounds_of(cx, window, "chat-option-search").top();
    cx.simulate_input(window, "ai");
    wait_until(cx, |cx| {
        shows(cx, window, "chat-option-row-model-haiku")
            && !shows(cx, window, "chat-option-row-model-opus")
    });
    assert_eq!(
        value_of(cx, window, "chat-option-count").as_deref(),
        Some("1 of 8")
    );
    let after = bounds_of(cx, window, "chat-option-search").top();
    assert!(
        f32::from(before - after).abs() < 0.5,
        "the field stays put: {before} then {after}"
    );
}

#[gpui::test]
fn a_query_with_no_match_says_so(cx: &mut TestAppContext) {
    let (_kagan, window, _data) =
        show_running_chat(cx, vec![described_model("default", SEARCHABLE_MODELS)]);
    wait_until(cx, |cx| shows(cx, window, "chat-model-chip"));
    click(cx, window, "chat-model-chip");
    wait_until(cx, |cx| shows(cx, window, "chat-option-overlay"));
    cx.simulate_input(window, "zzz");
    wait_until(cx, |cx| shows(cx, window, "chat-option-empty"));
    assert_eq!(
        label(cx, window, "chat-option-empty"),
        "No models match.",
        "an empty section says why it is empty"
    );
    assert_eq!(
        value_of(cx, window, "chat-option-count").as_deref(),
        Some("0 of 8")
    );
}

// An agent that offers no model still gives the bar one control over the groups it does offer.
#[gpui::test]
fn a_thread_with_no_model_names_its_first_group_and_tabs_to_a_pill(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_running_chat(
        cx,
        vec![offers(vec![
            effort(
                "medium",
                &[("low", "Low"), ("medium", "Medium"), ("high", "High")],
            ),
            group(
                "fast_mode",
                "Fast mode",
                "off",
                &[("off", "Off"), ("on", "On")],
            ),
        ])],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-model-chip"));
    assert_eq!(
        value_of(cx, window, "chat-model-chip").as_deref(),
        Some("Medium"),
        "the chip names the first group's value in force"
    );
    assert_eq!(label(cx, window, "chat-model-chip"), "Effort: Medium");
    click(cx, window, "chat-model-chip");
    wait_until(cx, |cx| shows(cx, window, "chat-group-thought_level-low"));
    assert!(
        !shows(cx, window, "chat-option-search"),
        "there is no model list to search"
    );
    // One Tab takes the first pill and Enter sends it. `press_key` sends the key up too, and the
    // kit's controls click on the key's release.
    press_key(cx, window, "tab");
    press_key(cx, window, "enter");
    wait_until(cx, |cx| {
        value_of(cx, window, "chat-note")
            .is_some_and(|text| text.contains("Could not change Effort to Low"))
    });
}

// A permission takes the box's place, so the popover the chip opened goes with it.
#[gpui::test]
fn a_permission_takes_an_open_popover_with_the_box(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let id = seed_running_thread(
        data.path(),
        vec![offers(vec![model(
            "opus",
            &[("opus", "Opus 5.5"), ("sonnet", "Sonnet 5.5")],
        )])],
    );
    reveal(cx, window, &id);
    wait_until(cx, |cx| shows(cx, window, "chat-model-chip"));
    click(cx, window, "chat-model-chip");
    wait_until(cx, |cx| shows(cx, window, "chat-option-overlay"));
    // The agent asks while the popover is open.
    let store = kg_store::Store::open(data.path().join("kagan.sqlite3")).unwrap();
    store
        .put_pending_interaction(&PendingInteraction {
            id: PendingInteractionId("ask_model".into()),
            thread_id: id.clone(),
            title: "Bash wants to run the tests".into(),
            options: permission_options(),
            fields: None,
            detail: None,
            other: false,
            created_at: Timestamp(3),
        })
        .unwrap();
    drop(store);
    refresh(cx, &id);
    wait_until(cx, |cx| {
        shows(cx, window, "chat-approval-ask_model") && !shows(cx, window, "chat-option-overlay")
    });
    // The card takes the box's place, so the box's own element is not drawn; the keyboard has to
    // be back on the draft, not on the field the popover dropped.
    let draft = cx.update(|cx| {
        kagan
            .read(cx)
            .chat_view()
            .expect("a chat")
            .read(cx)
            .focus_handle(cx)
    });
    let focused = cx
        .update_window(window, |_, window, cx| window.focused(cx))
        .expect("a window");
    assert_eq!(
        focused,
        Some(draft),
        "the card takes the popover's place, and the draft takes its keyboard"
    );
    // Answered elsewhere, the card goes; the popover it took must not come back with the chip.
    let store = kg_store::Store::open(data.path().join("kagan.sqlite3")).unwrap();
    store
        .delete_pending_interaction(&PendingInteractionId("ask_model".into()))
        .unwrap();
    drop(store);
    refresh(cx, &id);
    wait_until(cx, |cx| {
        shows(cx, window, "chat-model-chip") && !shows(cx, window, "chat-option-overlay")
    });
    assert_eq!(
        focused_of(cx, window, "chat-prompt"),
        Some(true),
        "the box returns with the draft and its keyboard"
    );
}

#[gpui::test]
fn a_permission_leaves_the_transcript_no_working_line(cx: &mut TestAppContext) {
    let (window, data) = show_approval(cx, ToolKind::Execute, permission_options(), None);
    let id = ThreadId("thr_chat".into());
    set_status(data.path(), &id, ThreadStatus::Active);
    refresh(cx, &id);
    answering(&id, cx);
    refresh(cx, &id);
    cx.run_until_parked();
    assert!(shows(cx, window, "chat-approval-pn_1"));
    assert!(
        !shows(cx, window, "chat-working"),
        "the permission card is the one thing to do, not work in progress"
    );
}

#[gpui::test]
fn a_cancelled_turn_says_it_stopped(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat_with(
        cx,
        vec![
            EventKind::Message {
                role: Role::User,
                text: "stop halfway".into(),
                message_id: None,
                attachments: Vec::new(),
            },
            EventKind::TurnStarted,
            tool(
                "t1",
                ToolKind::Read,
                ToolStatus::Completed,
                "Read file",
                Some(serde_json::json!({"file_path": "auth.spec.ts"})),
                Some("one line"),
            ),
            EventKind::Message {
                role: Role::Agent,
                text: "Found it.".into(),
                message_id: None,
                attachments: Vec::new(),
            },
            EventKind::TurnEnded {
                outcome: kg_domain::TurnOutcome::Interrupted,
                error: None,
            },
        ],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-turn-3"));
    assert_eq!(label(cx, window, "chat-turn-3"), "Worked for 1 s · stopped");
}

#[gpui::test]
fn the_state_word_sits_at_the_rows_right_end(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_running_chat(cx, Vec::new());
    let start = now(cx).0 - 1_000;
    emit(
        cx,
        Event {
            thread_id: ThreadId("thr_chat".into()),
            seq: 1,
            at: Timestamp(start),
            kind: call_again("t1", "cargo t", ToolStatus::InProgress),
        },
    );
    wait_until(cx, |cx| shows(cx, window, "chat-work-1"));
    assert_eq!(
        value_of(cx, window, "chat-row-meta-1").as_deref(),
        Some("1 s"),
        "the running row carries its time at the right end"
    );
    let (row_x, row_w) = span(cx, window, "chat-work-1").expect("the row");
    let (word_x, word_w) = span(cx, window, "chat-row-word-1").expect("the state word");
    assert!(
        word_x + word_w > row_x + row_w - 40.,
        "the word ends the row: {word_x}+{word_w} of {row_x}+{row_w}"
    );
    assert!(
        word_x > row_x + row_w / 2.,
        "the word is not glued to the command: {word_x} of {row_x}+{row_w}"
    );
}

#[gpui::test]
fn the_mode_chip_names_its_group_and_still_opens_its_menu(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_running_chat(
        cx,
        vec![mode("default", &[("default", "Manual"), ("plan", "Plan")])],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-option-mode"));
    // The group's word is not drawn, so the name carries it for a reader who cannot see the icon.
    assert_eq!(label(cx, window, "chat-option-mode"), "Mode: Manual");
    assert_eq!(
        value_of(cx, window, "chat-option-mode").as_deref(),
        Some("Manual")
    );
    click(cx, window, "chat-option-mode");
    wait_until(cx, |cx| shows(cx, window, "chat-option-mode-plan"));
}

#[gpui::test]
fn an_off_and_on_group_is_a_row_with_a_switch_in_the_popover(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_running_chat(
        cx,
        vec![group(
            "fast_mode",
            "Fast mode",
            "off",
            &[("off", "Off"), ("on", "On")],
        )],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-model-chip"));
    assert!(
        !shows(cx, window, "chat-option-fast_mode"),
        "a boolean is a row in the popover, never a chip of its own"
    );
    click(cx, window, "chat-model-chip");
    wait_until(cx, |cx| shows(cx, window, "chat-toggle-fast_mode"));
    assert_eq!(label(cx, window, "chat-toggle-fast_mode"), "Fast mode: Off");
    assert_eq!(
        selected_of(cx, window, "chat-toggle-fast_mode"),
        Some(false),
        "off is not lit"
    );
    assert!(
        !shows(cx, window, "chat-toggle-fast_mode-off"),
        "a switch has no menu of two rows"
    );
    click(cx, window, "chat-toggle-fast_mode");
    wait_until(cx, |cx| {
        value_of(cx, window, "chat-note")
            .is_some_and(|text| text.contains("Could not change Fast mode to On"))
    });
}

#[gpui::test]
fn a_switch_named_by_its_on_value_is_lit(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_running_chat(
        cx,
        vec![group(
            "fast_mode",
            "Fast mode",
            "on",
            &[("off", "Off"), ("on", "On")],
        )],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-model-chip"));
    click(cx, window, "chat-model-chip");
    wait_until(cx, |cx| shows(cx, window, "chat-toggle-fast_mode"));
    assert_eq!(label(cx, window, "chat-toggle-fast_mode"), "Fast mode: On");
    assert_eq!(
        selected_of(cx, window, "chat-toggle-fast_mode"),
        Some(true),
        "on is lit"
    );
}

#[gpui::test]
fn a_risky_switch_asks_once_before_it_turns_on(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_running_chat(
        cx,
        vec![mode("off", &[("off", "Off"), ("on", "Bypass permissions")])],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-option-mode"));
    assert_eq!(label(cx, window, "chat-option-mode"), "Mode: Off");
    click(cx, window, "chat-option-mode");
    wait_until(cx, |cx| dialog(cx, window));
    assert!(
        !shows(cx, window, "chat-note"),
        "a risky mode reaches the agent only after the person confirms"
    );
    cx.dispatch_action(window, gpui_kit::base::actions::Cancel);
    wait_until(cx, |cx| !dialog(cx, window));
    assert!(!shows(cx, window, "chat-note"), "cancel dispatches nothing");
    assert_eq!(
        value_of(cx, window, "chat-option-mode").as_deref(),
        Some("Off"),
        "the switch stays where it was"
    );

    click(cx, window, "chat-option-mode");
    wait_until(cx, |cx| dialog(cx, window));
    cx.dispatch_action(
        window,
        gpui_kit::base::actions::Confirm { secondary: false },
    );
    wait_until(cx, |cx| shows(cx, window, "chat-note"));
    assert!(
        value_of(cx, window, "chat-note").is_some_and(|text| text
            .contains("Could not change Mode")
            && text.contains("not running")),
        "the confirmed value is the one the agent is asked for"
    );
}

#[gpui::test]
fn send_is_a_line_ring_until_there_is_something_to_say(cx: &mut TestAppContext) {
    use gpui_kit::component::ActiveTheme as _;
    let (_kagan, window, _data) = show_running_chat(cx, Vec::new());
    wait_until(cx, |cx| shows(cx, window, "chat-send"));
    let (box_fill, ring, ready) = cx.update(|cx| {
        (
            cx.theme().secondary,
            cx.theme().border,
            cx.theme().button_primary,
        )
    });
    assert!(
        ringed_with(cx, window, "chat-send", ring),
        "an empty box keeps a quiet Send: a 1-point line ring"
    );
    assert!(
        !filled_with(cx, window, "chat-send", box_fill),
        "the quiet disc is not the box's own fill"
    );
    assert!(
        !filled_with(cx, window, "chat-send", ready),
        "nothing to send, no fill"
    );

    click(cx, window, "chat-prompt");
    cx.simulate_input(window, "hello");
    cx.run_until_parked();
    wait_until(cx, |cx| filled_with(cx, window, "chat-send", ready));
}

#[gpui::test]
fn send_shows_loading_while_a_send_is_in_flight(cx: &mut TestAppContext) {
    use gpui_kit::component::ActiveTheme as _;
    let (chat, window, _data) = typing_chat(cx);
    wait_until(cx, |cx| shows(cx, window, "chat-send"));
    let (ring, ready) = cx.update(|cx| (cx.theme().border, cx.theme().button_primary));

    click(cx, window, "chat-prompt");
    cx.simulate_input(window, "hello");
    cx.run_until_parked();
    wait_until(cx, |cx| {
        filled_with(cx, window, "chat-send", ready)
            && disabled(cx, window, "chat-send") == Some(false)
    });

    cx.update(|cx| chat.update(cx, crate::kagan::chat::ChatView::pretend_sending));
    wait_until(cx, |cx| disabled(cx, window, "chat-send") == Some(true));
    let has_fill = cx
        .update_window(window, |_, window, _| {
            let bounds = crate::ui_registry::find(window, &ElementId::Name("chat-send".into()))
                .expect("chat-send")
                .bounds;
            let scale = window.scale_factor();
            let (left, top) = (
                f32::from(bounds.origin.x) * scale,
                f32::from(bounds.origin.y) * scale,
            );
            let (right, bottom) = (
                left + f32::from(bounds.size.width) * scale,
                top + f32::from(bounds.size.height) * scale,
            );
            window.painted_quads().iter().any(|quad| {
                let middle = quad.bounds.center();
                let (x, y) = (middle.x.as_f32(), middle.y.as_f32());
                quad.background != gpui::transparent_black().into()
                    && x > left
                    && x < right
                    && y > top
                    && y < bottom
            })
        })
        .unwrap();
    assert!(
        has_fill,
        "an in-flight send keeps the filled primary loading button, not the empty ring"
    );
    assert!(
        !ringed_with(cx, window, "chat-send", ring),
        "an in-flight send does not fall back to the empty 1-point ring"
    );
}

// One note in one tone: an empty send is a Hint, not a failure, and the first keystroke clears it
// because it was about the box as it stood before the person typed.
#[gpui::test]
fn an_empty_send_says_its_hint_once_and_typing_clears_it(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_running_chat(cx, Vec::new());
    wait_until(cx, |cx| shows(cx, window, "chat-send"));
    click(cx, window, "chat-prompt");
    cx.simulate_keystrokes(window, "enter");
    wait_until(cx, |cx| shows(cx, window, "chat-note"));
    assert_eq!(label(cx, window, "chat-note"), "Hint");
    assert_eq!(
        value_of(cx, window, "chat-note").as_deref(),
        Some("Type a prompt or add a file.")
    );
    cx.simulate_input(window, "h");
    cx.run_until_parked();
    assert!(
        !shows(cx, window, "chat-note"),
        "the first keystroke cleared the note"
    );
}

#[gpui::test]
fn the_mode_and_model_chips_share_send_s_height(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_running_chat(
        cx,
        vec![offers(vec![
            mode("default", &[("default", "Manual"), ("plan", "Plan")]),
            model("opus", &[("opus", "Opus 5.5"), ("sonnet", "Sonnet 5.5")]),
            group(
                "fast_mode",
                "Fast mode",
                "off",
                &[("off", "Off"), ("on", "On")],
            ),
        ])],
    );
    wait_until(cx, |cx| {
        shows(cx, window, "chat-send")
            && shows(cx, window, "chat-option-mode")
            && shows(cx, window, "chat-model-chip")
    });
    let height = |cx: &mut TestAppContext, name: &str| {
        cx.update_window(window, |_, window, _| {
            crate::ui_registry::find(window, &ElementId::Name(name.to_owned().into()))
                .map(|element| f32::from(element.bounds.size.height))
                .expect("an element")
        })
        .unwrap()
    };
    let (mode_x, _) = span(cx, window, "chat-option-mode").expect("the mode chip");
    let (chip_x, chip_w) = span(cx, window, "chat-model-chip").expect("the model chip");
    let (send_x, send_w) = span(cx, window, "chat-send").expect("Send");
    assert_eq!(
        height(cx, "chat-send"),
        height(cx, "chat-option-mode"),
        "the bar is one height"
    );
    assert_eq!(
        height(cx, "chat-model-chip"),
        height(cx, "chat-option-mode"),
        "the model chip is at its neighbours' height"
    );
    assert!(
        (send_w - height(cx, "chat-send")).abs() < 1.,
        "Send is round: {send_w} wide"
    );
    assert!(
        mode_x < chip_x && chip_x + chip_w <= send_x,
        "the mode, then the model chip, then Send: {mode_x} {chip_x}+{chip_w} {send_x}"
    );
    assert!(
        !shows(cx, window, "chat-option-fast_mode"),
        "a boolean option stays in the popover, not in the bar"
    );
}

#[gpui::test]
fn a_long_chip_value_truncates_and_leaves_send_in_the_row(cx: &mut TestAppContext) {
    let long = "OpenCode Go / DeepSeek V4.1 Flash 1017, a reasoning model with a very long name \
                that no chip should ever push Send out of the bar for";
    let (_kagan, window, _data) =
        show_running_chat(cx, vec![group("model", "Model", long, &[(long, long)])]);
    wait_until(cx, |cx| {
        shows(cx, window, "chat-model-chip") && shows(cx, window, "chat-send")
    });
    let (box_x, _, box_w, _) = {
        let bounds = cx
            .update_window(window, |_, window, _| {
                crate::ui_registry::find(window, &ElementId::Name("chat-box".into()))
                    .expect("the box")
                    .bounds
            })
            .unwrap();
        (
            f32::from(bounds.origin.x),
            f32::from(bounds.origin.y),
            f32::from(bounds.size.width),
            f32::from(bounds.size.height),
        )
    };
    let (chip_x, chip_w) = span(cx, window, "chat-model-chip").expect("the model chip");
    let (send_x, send_w) = span(cx, window, "chat-send").expect("Send");
    assert!(
        send_x + send_w <= box_x + box_w - 8.,
        "Send stays inside the box: {} of {}",
        send_x + send_w,
        box_x + box_w
    );
    assert!(
        chip_x + chip_w < send_x,
        "the chip gives way rather than overlapping Send: {} of {send_x}",
        chip_x + chip_w
    );
    assert!(
        chip_w < 720.,
        "the value is cut to the room the bar has: {chip_w} wide"
    );
    assert_eq!(
        label(cx, window, "chat-model-chip"),
        format!("Model: {long}"),
        "the whole value stays in the name and the tooltip"
    );
}

#[gpui::test]
fn the_text_the_first_control_and_send_share_one_inset(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_running_chat(
        cx,
        vec![offers(vec![
            mode("default", &[("default", "Manual"), ("plan", "Plan")]),
            group(
                "fast_mode",
                "Fast mode",
                "off",
                &[("off", "Off"), ("on", "On")],
            ),
        ])],
    );
    wait_until(cx, |cx| {
        shows(cx, window, "chat-send") && shows(cx, window, "chat-option-mode")
    });
    let bounds = |cx: &mut TestAppContext, name: &str| {
        cx.update_window(window, |_, window, _| {
            let bounds = crate::ui_registry::find(window, &ElementId::Name(name.to_owned().into()))
                .expect("an element")
                .bounds;
            (
                f32::from(bounds.origin.x),
                f32::from(bounds.origin.y),
                f32::from(bounds.size.width),
                f32::from(bounds.size.height),
            )
        })
        .unwrap()
    };
    let (box_x, box_y, box_w, box_h) = bounds(cx, "chat-box");
    let (prompt_x, prompt_y, _, prompt_h) = bounds(cx, "chat-prompt");
    let (_chip_x, chip_y, _, chip_h) = bounds(cx, "chat-option-mode");
    let (control_x, _, _, _) = bounds(cx, "chat-attach");
    let (send_x, _, send_w, _) = bounds(cx, "chat-send");
    let inset = prompt_x - box_x;
    assert!(
        (inset - 13.).abs() < 1.,
        "the box's 1 px border and 12 px padding put the text 13 px in: {inset}"
    );
    assert!(
        (prompt_x - control_x).abs() < 1.,
        "the text and the bar's first control share a left edge: {prompt_x} against {control_x}"
    );
    assert!(
        (box_x + box_w - (send_x + send_w) - (inset + 8.)).abs() < 1.,
        "Send mirrors the text's edge, 8 px for the chip's own inset: {}",
        box_x + box_w - (send_x + send_w)
    );
    assert!(
        (prompt_y - box_y - inset).abs() < 1.,
        "the text sits as far from the top as the bar from the sides: {}",
        prompt_y - box_y
    );
    assert!(
        (box_y + box_h - (chip_y + chip_h) - inset).abs() < 1.,
        "the bar sits as far from the bottom as from the sides: {}",
        box_y + box_h - (chip_y + chip_h)
    );
    assert!(
        (chip_y - (prompt_y + prompt_h) - 8.).abs() < 1.,
        "the chip row sits one step under the line: {}",
        chip_y - (prompt_y + prompt_h)
    );
}

fn always_options() -> Vec<InteractionOption> {
    vec![
        InteractionOption {
            id: "reject-once".into(),
            label: "Deny".into(),
            description: None,
            role: Some(OptionRole::Destructive),
        },
        InteractionOption {
            id: "allow-always".into(),
            label: "Always allow".into(),
            description: None,
            role: None,
        },
        InteractionOption {
            id: "allow-once".into(),
            label: "Allow once".into(),
            description: None,
            role: Some(OptionRole::Primary),
        },
    ]
}

#[gpui::test]
fn the_approval_card_states_what_always_allow_grants(cx: &mut TestAppContext) {
    let (window, _data) = show_approval(cx, ToolKind::Execute, always_options(), None);
    assert!(shows(cx, window, "chat-approval-scope-pn_1"));
    assert_eq!(
        value_of(cx, window, "chat-approval-scope-pn_1").as_deref(),
        Some("Always allow stops this agent asking before this kind of call.")
    );
}

#[gpui::test]
fn a_card_without_always_allow_offers_no_scope(cx: &mut TestAppContext) {
    let (window, _data) = show_approval(cx, ToolKind::Execute, permission_options(), None);
    assert!(!shows(cx, window, "chat-approval-scope-pn_1"));
}

// A chat whose agent is answering, so a send waits instead of going out.
fn answering(id: &ThreadId, cx: &mut TestAppContext) {
    cx.update(|cx| {
        kg_core::Workspace::global(cx).update(cx, |workspace, cx| workspace.pretend_chat(id, cx));
    });
    cx.run_until_parked();
}

fn waiting(id: &ThreadId, cx: &mut TestAppContext) -> Vec<String> {
    cx.read(|cx| {
        kg_core::Workspace::global(cx)
            .read(cx)
            .queued(id)
            .iter()
            .map(|row| row.text.clone())
            .collect()
    })
}

fn answering_chat(
    cx: &mut TestAppContext,
) -> (
    Entity<crate::kagan::Kagan>,
    AnyWindowHandle,
    tempfile::TempDir,
    ThreadId,
) {
    let (kagan, window, data) = open(cx);
    let id = seed_thread(data.path(), Vec::new());
    set_status(data.path(), &id, ThreadStatus::Active);
    reveal(cx, window, &id);
    answering(&id, cx);
    wait_until(cx, |cx| shows(cx, window, "chat-send"));
    (kagan, window, data, id)
}

#[gpui::test]
fn a_send_while_the_agent_answers_waits_over_the_box_and_deletes(cx: &mut TestAppContext) {
    let (kagan, window, _data, id) = answering_chat(cx);
    let chat = cx
        .update(|cx| kagan.read(cx).chat_view())
        .expect("the chat on screen");
    cx.update_window(window, |_, window, cx| {
        chat.update(cx, |chat, cx| chat.set_draft("two".into(), window, cx));
    })
    .unwrap();
    wait_until(cx, |cx| disabled(cx, window, "chat-send") == Some(false));
    click(cx, window, "chat-send");
    wait_until(cx, |cx| shows(cx, window, "chat-queue-1"));
    assert_eq!(waiting(&id, cx), ["two"]);
    assert_eq!(value_of(cx, window, "chat-queue-1").as_deref(), Some("two"));
    assert_eq!(
        value_of(cx, window, "chat-prompt").as_deref(),
        Some(""),
        "the box gave the text to the queue"
    );
    assert!(
        row_top(cx, window, "chat-queue-1") < row_top(cx, window, "chat-box"),
        "the queue sits over the box"
    );
    assert_eq!(
        value_of(cx, window, "chat-queue-label").as_deref(),
        Some("Queued"),
        "the word says what the rows above the box are"
    );
    assert!(
        row_top(cx, window, "chat-queue-label") < row_top(cx, window, "chat-queue-1"),
        "the word sits over the rows it names"
    );
    for action in [
        "chat-queue-steer-1",
        "chat-queue-edit-1",
        "chat-queue-delete-1",
    ] {
        assert!(shows(cx, window, action), "{action} is a row action");
    }
    click(cx, window, "chat-queue-delete-1");
    wait_until(cx, |cx| !shows(cx, window, "chat-queue-1"));
    assert!(
        waiting(&id, cx).is_empty(),
        "a deleted message is never sent"
    );
}

#[gpui::test]
fn a_multiline_queued_message_stays_on_one_row(cx: &mut TestAppContext) {
    let (kagan, window, _data, _id) = answering_chat(cx);
    let chat = cx
        .update(|cx| kagan.read(cx).chat_view())
        .expect("the chat on screen");
    cx.update_window(window, |_, window, cx| {
        chat.update(cx, |chat, cx| {
            chat.set_draft("one\ntwo\nthree".into(), window, cx);
        });
    })
    .unwrap();
    wait_until(cx, |cx| disabled(cx, window, "chat-send") == Some(false));
    click(cx, window, "chat-send");
    wait_until(cx, |cx| shows(cx, window, "chat-queue-1"));
    let text = value_of(cx, window, "chat-queue-1").expect("the queued row's text");
    assert!(
        !text.contains('\n'),
        "the row reads on one line, or its lines draw over the label and the box: {text:?}"
    );
    let one = cx.update(|cx| crate::theme::row_height(cx));
    assert_eq!(
        height_of(cx, window, "chat-queue-1"),
        one,
        "a queued message with newlines is still one row tall"
    );
    assert!(
        row_top(cx, window, "chat-queue-1") < row_top(cx, window, "chat-box"),
        "the queue sits over the box"
    );
}

#[gpui::test]
fn a_short_output_block_is_only_as_tall_as_its_lines(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat_with(
        cx,
        vec![tool(
            "t1",
            ToolKind::Execute,
            ToolStatus::Completed,
            "Ran command",
            Some(serde_json::json!({"command": "ls"})),
            Some("one"),
        )],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-work-1"));
    click(cx, window, "chat-work-1");
    wait_until(cx, |cx| shows(cx, window, "chat-terminal-1"));
    let height = height_of(cx, window, "chat-terminal-1");
    assert!(height < 60., "a one-line block took {height}");
}

#[gpui::test]
fn a_long_output_block_stops_at_its_maximum(cx: &mut TestAppContext) {
    let lines = (0..40)
        .map(|n| format!("line {n}"))
        .collect::<Vec<_>>()
        .join("\n");
    let (_kagan, window, _data) = show_chat_with(
        cx,
        vec![tool(
            "t1",
            ToolKind::Execute,
            ToolStatus::Completed,
            "Ran command",
            Some(serde_json::json!({"command": "ls"})),
            Some(&lines),
        )],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-work-1"));
    click(cx, window, "chat-work-1");
    wait_until(cx, |cx| shows(cx, window, "chat-terminal-1"));
    let height = height_of(cx, window, "chat-terminal-1");
    assert_eq!(height, 240., "a forty-line block took {height}");
}

#[gpui::test]
fn an_output_block_reads_without_the_agents_fence(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat_with(
        cx,
        vec![tool(
            "t1",
            ToolKind::Execute,
            ToolStatus::Completed,
            "Ran command",
            Some(serde_json::json!({"command": "ls"})),
            Some("```console\none\ntwo\n```"),
        )],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-work-1"));
    click(cx, window, "chat-work-1");
    wait_until(cx, |cx| shows(cx, window, "chat-terminal-1"));
    assert_eq!(
        value_of(cx, window, "chat-terminal-1").as_deref(),
        Some("one\ntwo")
    );
}

#[gpui::test]
fn a_blocks_copy_waits_for_the_pointer_and_copies_what_it_shows(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat_with(
        cx,
        vec![tool(
            "t1",
            ToolKind::Execute,
            ToolStatus::Completed,
            "Ran command",
            Some(serde_json::json!({"command": "ls"})),
            Some("one\ntwo"),
        )],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-work-1"));
    click(cx, window, "chat-work-1");
    wait_until(cx, |cx| shows(cx, window, "chat-terminal-1"));
    assert!(
        !shows(cx, window, "chat-terminal-1-copy"),
        "a block's Copy waits for the pointer"
    );
    crate::tests::sidebar::layout::hover_row(cx, window, "chat-terminal-1");
    wait_until(cx, |cx| shows(cx, window, "chat-terminal-1-copy"));
    click(cx, window, "chat-terminal-1-copy");
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some("one\ntwo"));
}

// A chat on a window of its own: a resize reaches the row without the sidebars' minimums.
fn chat_window(
    cx: &mut TestAppContext,
    events: Vec<EventKind>,
) -> (AnyWindowHandle, tempfile::TempDir) {
    let (kagan, _window, data) = open(cx);
    let id = seed_running_thread(data.path(), events);
    refresh(cx, &id);
    answering(&id, cx);
    let handle = cx.add_window(|window, cx| {
        crate::kagan::chat::ChatView::new(
            id.clone(),
            kagan.downgrade(),
            crate::kagan::chat::Place::Center,
            window,
            cx,
        )
    });
    let window: AnyWindowHandle = handle.into();
    wait_until(cx, |cx| shows(cx, window, "chat-transcript"));
    (window, data)
}

// The same call twice: the row's span is what the two events are apart.
fn call_again(id: &str, command: &str, status: ToolStatus) -> EventKind {
    tool(
        id,
        ToolKind::Execute,
        status,
        "Ran command",
        Some(serde_json::json!({ "command": command })),
        None,
    )
}

#[gpui::test]
fn a_running_turn_reads_as_one_live_row(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_busy_chat(cx, Vec::new());
    let start = now(cx).0 - 1_000;
    emit(
        cx,
        Event {
            thread_id: ThreadId("thr_chat".into()),
            seq: 1,
            at: Timestamp(start),
            kind: EventKind::TurnStarted,
        },
    );
    emit(
        cx,
        Event {
            thread_id: ThreadId("thr_chat".into()),
            seq: 2,
            at: Timestamp(start),
            kind: call_again("t1", "cargo t", ToolStatus::Completed),
        },
    );
    emit(
        cx,
        Event {
            thread_id: ThreadId("thr_chat".into()),
            seq: 3,
            at: Timestamp(start + 1_000),
            kind: call_again("t2", "cargo test one", ToolStatus::InProgress),
        },
    );
    wait_until(cx, |cx| shows(cx, window, "chat-turn-2"));
    assert_eq!(
        label(cx, window, "chat-turn-2"),
        "Working · 2 steps Running command cargo test one",
        "the live row counts its steps and names the one it is on"
    );
    assert_eq!(
        value_of(cx, window, "chat-turn-2").as_deref(),
        Some("collapsed · busy")
    );
    assert!(
        value_of(cx, window, "chat-row-turn-meta-2").as_deref() == Some("1 s"),
        "the live row says how long it has run, with its unit"
    );
    assert!(
        !shows(cx, window, "chat-work-2"),
        "the steps stay hidden until the person opens them"
    );
    click(cx, window, "chat-turn-2");
    wait_until(cx, |cx| shows(cx, window, "chat-work-2"));
    assert_eq!(
        label(cx, window, "chat-turn-2"),
        "Working · 2 steps Running command cargo test one",
        "opening the steps does not change what the row says"
    );
}

#[gpui::test]
fn the_terminal_key_takes_the_chat_back_from_the_sidebar(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat_with(cx, Vec::new());
    cx.simulate_keystrokes(window, &chord("FocusSidebar"));
    cx.run_until_parked();
    assert_ne!(
        focused_of(cx, window, "chat-prompt"),
        Some(true),
        "the sidebar has the keyboard"
    );
    cx.simulate_keystrokes(window, &chord("FocusTerminal"));
    cx.run_until_parked();
    assert_eq!(focused_of(cx, window, "chat-prompt"), Some(true));
    assert!(
        !shows(cx, window, "note"),
        "a chat is the centre, not an error"
    );
}

#[gpui::test]
fn the_secondary_enter_steers_the_draft_into_the_queue_first(cx: &mut TestAppContext) {
    let (kagan, window, _data, id) = answering_chat(cx);
    let chat = cx
        .update(|cx| kagan.read(cx).chat_view())
        .expect("the chat on screen");
    cx.update_window(window, |_, window, cx| {
        chat.update(cx, |chat, cx| chat.set_draft("now".into(), window, cx));
    })
    .unwrap();
    click(cx, window, "chat-prompt");
    wait_until(cx, |cx| focused_of(cx, window, "chat-prompt") == Some(true));
    let steer = if cfg!(target_os = "macos") {
        "cmd-enter"
    } else {
        "ctrl-enter"
    };
    cx.simulate_keystrokes(window, steer);
    wait_until(cx, |cx| shows(cx, window, "chat-queue-1"));
    assert_eq!(waiting(&id, cx), ["now"]);
}

#[gpui::test]
fn edit_rewrites_the_waiting_message_and_cancel_leaves_it(cx: &mut TestAppContext) {
    let (kagan, window, _data, id) = answering_chat(cx);
    let chat = cx
        .update(|cx| kagan.read(cx).chat_view())
        .expect("the chat on screen");
    cx.update_window(window, |_, window, cx| {
        chat.update(cx, |chat, cx| chat.set_draft("two".into(), window, cx));
    })
    .unwrap();
    wait_until(cx, |cx| disabled(cx, window, "chat-send") == Some(false));
    click(cx, window, "chat-send");
    wait_until(cx, |cx| shows(cx, window, "chat-queue-1"));
    click(cx, window, "chat-queue-edit-1");
    wait_until(cx, |cx| shows(cx, window, "chat-queue-edit"));
    cx.simulate_keystrokes(window, "x");
    click(cx, window, "chat-queue-save");
    wait_until(cx, |cx| waiting(&id, cx) == ["twox"]);
    wait_until(cx, |cx| !shows(cx, window, "chat-queue-edit"));
    click(cx, window, "chat-queue-edit-1");
    wait_until(cx, |cx| shows(cx, window, "chat-queue-edit"));
    click(cx, window, "chat-queue-cancel");
    wait_until(cx, |cx| !shows(cx, window, "chat-queue-edit"));
    assert_eq!(waiting(&id, cx), ["twox"], "cancel keeps the text");
}

#[gpui::test]
fn a_group_a_mid_turn_message_closed_does_not_read_stopped(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_running_chat(
        cx,
        vec![
            EventKind::TurnStarted,
            call_again("t1", "cargo t", ToolStatus::Completed),
            message("m1", "one moment"),
        ],
    );
    answering(&ThreadId("thr_chat".into()), cx);
    refresh(cx, &ThreadId("thr_chat".into()));
    wait_until(cx, |cx| shows(cx, window, "chat-turn-2"));
    assert_eq!(
        label(cx, window, "chat-turn-2"),
        "Worked for 1 s · 1 step",
        "a group a message closed on a running thread is done, not stopped"
    );
    wait_until(cx, |cx| shows(cx, window, "chat-working"));
    assert!(
        shows(cx, window, "chat-working"),
        "nothing live is last, so the line is the transcript's one working mark"
    );
    // A message is a boundary: the work after it opens a group below it and is the live last row.
    let at = now(cx);
    emit(
        cx,
        Event {
            thread_id: ThreadId("thr_chat".into()),
            seq: 4,
            at,
            kind: call_again("t2", "cargo test one", ToolStatus::InProgress),
        },
    );
    wait_until(cx, |cx| {
        label(cx, window, "chat-turn-4") == "Working · 1 step Running command cargo test one"
    });
    assert_eq!(
        label(cx, window, "chat-turn-2"),
        "Worked for 1 s · 1 step",
        "the run above the message keeps its own end"
    );
    assert!(
        !shows(cx, window, "chat-working"),
        "the live group below the message is the only working mark"
    );
}

#[gpui::test]
fn a_groups_span_is_the_turn_it_belongs_to(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_busy_chat(cx, Vec::new());
    let start = now(cx).0 - 40_000;
    emit(
        cx,
        Event {
            thread_id: ThreadId("thr_chat".into()),
            seq: 1,
            at: Timestamp(start),
            kind: EventKind::TurnStarted,
        },
    );
    emit(
        cx,
        Event {
            thread_id: ThreadId("thr_chat".into()),
            seq: 2,
            at: Timestamp(start + 40_000),
            kind: call_again("t1", "cargo t", ToolStatus::Completed),
        },
    );
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "chat-row-turn-meta-2"));
    assert_eq!(
        value_of(cx, window, "chat-row-turn-meta-2").as_deref(),
        Some("40 s"),
        "the live row counts from the turn's start, not from its first step"
    );
    emit(
        cx,
        Event {
            thread_id: ThreadId("thr_chat".into()),
            seq: 3,
            at: Timestamp(start + 59_000),
            kind: EventKind::TurnEnded {
                outcome: kg_domain::TurnOutcome::Completed,
                error: None,
            },
        },
    );
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "chat-turn-2"));
    assert_eq!(
        label(cx, window, "chat-turn-2"),
        "Worked for 59 s · 1 step",
        "the finished group spans the turn, not only its one call"
    );
}

#[gpui::test]
fn a_running_steps_time_counts_while_no_event_arrives(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_busy_chat(cx, Vec::new());
    let start = now(cx).0 - 32_000;
    emit(
        cx,
        Event {
            thread_id: ThreadId("thr_chat".into()),
            seq: 1,
            at: Timestamp(start),
            kind: call_again("t1", "cargo t", ToolStatus::InProgress),
        },
    );
    wait_until(cx, |cx| {
        value_of(cx, window, "chat-row-meta-1").as_deref() == Some("32 s")
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    wait_until(cx, |cx| {
        value_of(cx, window, "chat-row-meta-1").as_deref() == Some("33 s")
    });
    emit(
        cx,
        Event {
            thread_id: ThreadId("thr_chat".into()),
            seq: 2,
            at: Timestamp(start + 34_000),
            kind: call_again("t1", "cargo t", ToolStatus::Completed),
        },
    );
    wait_until(cx, |cx| {
        value_of(cx, window, "chat-row-meta-1").as_deref() == Some("34 s")
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(3));
    cx.run_until_parked();
    assert_eq!(
        value_of(cx, window, "chat-row-meta-1").as_deref(),
        Some("34 s"),
        "a finished step keeps the time it took, whatever the clock does later"
    );
}

#[gpui::test]
fn a_running_groups_time_counts_while_no_event_arrives(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_busy_chat(cx, Vec::new());
    let start = now(cx).0 - 5_000;
    emit(
        cx,
        Event {
            thread_id: ThreadId("thr_chat".into()),
            seq: 1,
            at: Timestamp(start),
            kind: EventKind::TurnStarted,
        },
    );
    emit(
        cx,
        Event {
            thread_id: ThreadId("thr_chat".into()),
            seq: 2,
            at: Timestamp(start),
            kind: call_again("t1", "cargo t", ToolStatus::InProgress),
        },
    );
    wait_until(cx, |cx| {
        value_of(cx, window, "chat-row-turn-meta-2").as_deref() == Some("5 s")
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    wait_until(cx, |cx| {
        value_of(cx, window, "chat-row-turn-meta-2").as_deref() == Some("6 s")
    });
    emit(
        cx,
        Event {
            thread_id: ThreadId("thr_chat".into()),
            seq: 3,
            at: Timestamp(start + 9_000),
            kind: EventKind::TurnEnded {
                outcome: kg_domain::TurnOutcome::Completed,
                error: None,
            },
        },
    );
    wait_until(cx, |cx| {
        label(cx, window, "chat-turn-2") == "Worked for 9 s · 1 step"
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(3));
    cx.run_until_parked();
    assert_eq!(
        label(cx, window, "chat-turn-2"),
        "Worked for 9 s · 1 step",
        "a finished turn keeps the time it took, whatever the clock does later"
    );
}

#[gpui::test]
fn the_narrowest_row_keeps_its_state_word_and_its_number_whole(cx: &mut TestAppContext) {
    let (window, _data) = chat_window(cx, Vec::new());
    // The narrowest the window lets a chat's column be, where a row has the least room.
    cx.simulate_window_resize(window, gpui::size(gpui::px(480.), gpui::px(600.)));
    // A call that has been running for 28 s: the row's number is a span, with its unit.
    let end = now(cx).0;
    emit(
        cx,
        Event {
            thread_id: ThreadId("thr_chat".into()),
            seq: 1,
            at: Timestamp(end - 28_000),
            kind: call_again("t1", "cargo t", ToolStatus::InProgress),
        },
    );
    emit(
        cx,
        Event {
            thread_id: ThreadId("thr_chat".into()),
            seq: 2,
            at: Timestamp(end),
            kind: call_again("t1", "cargo t", ToolStatus::InProgress),
        },
    );
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "chat-work-1"));
    let row = bounds_of(cx, window, "chat-work-1");
    let right = row.origin.x + row.size.width;
    let word = bounds_of(cx, window, "chat-row-word-1");
    assert!(
        word.origin.x + word.size.width <= right,
        "the busy word ends past the row's edge, where it is cut to `bus`: {} of {right}",
        word.origin.x + word.size.width
    );
    let meta = bounds_of(cx, window, "chat-row-meta-1");
    assert!(
        meta.origin.x + meta.size.width <= right,
        "the number ends past the row's edge, where its unit is cut: {} of {right}",
        meta.origin.x + meta.size.width
    );
    assert_eq!(
        value_of(cx, window, "chat-row-meta-1").as_deref(),
        Some("28 s")
    );
}

#[gpui::test]
fn a_long_tool_name_is_cut_so_the_rows_state_word_shows(cx: &mut TestAppContext) {
    let long = "a_name_that_goes_on_and_on".repeat(10);
    let (window, _data) = chat_window(
        cx,
        vec![EventKind::Tool(ToolCall {
            id: "t1".into(),
            name: Some(format!("mcp__{long}__{long}")),
            kind: Some(ToolKind::Other),
            title: Some("Do a thing".into()),
            status: Some(ToolStatus::InProgress),
            input: None,
            output: None,
            diff: Vec::new(),
            locations: Vec::new(),
            approval: None,
        })],
    );
    cx.simulate_window_resize(window, gpui::size(gpui::px(480.), gpui::px(600.)));
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "chat-work-1"));
    let row = bounds_of(cx, window, "chat-work-1");
    let word = bounds_of(cx, window, "chat-row-word-1");
    assert!(
        word.origin.x + word.size.width <= row.origin.x + row.size.width,
        "a name the agent makes long is cut, so the state word stays inside the row"
    );
    let name = label(cx, window, "chat-work-1");
    assert!(
        name.starts_with("Calling a_name_that_goes_on"),
        "the row names the tool it is calling: {name}"
    );
    assert!(
        name.contains('…'),
        "the name is cut where it is too long: {name}"
    );
    assert!(name.ends_with("busy"), "the state word is whole: {name}");
}

#[gpui::test]
fn a_heredoc_command_reads_on_one_line(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat_with(
        cx,
        vec![tool(
            "t1",
            ToolKind::Execute,
            ToolStatus::Completed,
            "Ran command",
            Some(serde_json::json!({
                "command": "cd repo && python3 - <<'PY'\nfrom pathlib import Path\nprint(Path('src/lib.rs').read_text())\nPY"
            })),
            Some("ok"),
        )],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-work-1"));
    let name = label(cx, window, "chat-work-1");
    assert!(
        !name.contains('\n'),
        "the row's title is one line, or its lines draw over its neighbours: {name:?}"
    );
    let one = cx.update(|cx| crate::theme::row_height(cx));
    assert_eq!(
        height_of(cx, window, "chat-work-1"),
        one,
        "a command with newlines is still one row tall"
    );
}

#[gpui::test]
fn an_unrecognised_call_names_the_tools_own_name(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat_with(
        cx,
        vec![EventKind::Tool(ToolCall {
            id: "t1".into(),
            name: Some("execute".into()),
            kind: Some(ToolKind::Other),
            title: Some("execute".into()),
            status: Some(ToolStatus::Completed),
            input: Some(serde_json::json!({ "command": "pwd" })),
            output: Some("one".into()),
            diff: Vec::new(),
            locations: Vec::new(),
            approval: None,
        })],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-work-1"));
    assert_eq!(
        label(cx, window, "chat-work-1"),
        "Used execute",
        "a call kagan does not know still names the tool that ran"
    );
}

#[gpui::test]
fn a_turn_whose_thread_stopped_does_not_read_working(cx: &mut TestAppContext) {
    // The quit path writes no end event for the turn, so the log's last turn is still open.
    let (_kagan, window, _data) = show_chat_with(
        cx,
        vec![
            EventKind::TurnStarted,
            call_again("t1", "cargo t", ToolStatus::Completed),
        ],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-turn-2"));
    assert_eq!(
        label(cx, window, "chat-turn-2"),
        "Worked for 1 s · stopped",
        "a thread that is not running has no answer coming"
    );
    assert_eq!(
        value_of(cx, window, "chat-turn-2").as_deref(),
        Some("collapsed · done"),
        "the group carries no busy mark once its thread stopped"
    );
}

#[gpui::test]
fn an_expanded_command_shows_the_whole_command(cx: &mut TestAppContext) {
    let command = "cd repo && python3 - <<'PY'\nfrom pathlib import Path\nprint(Path('src/lib.rs').read_text())\nPY";
    let (_kagan, window, _data) = show_chat_with(
        cx,
        vec![tool(
            "t1",
            ToolKind::Execute,
            ToolStatus::Completed,
            "Ran command",
            Some(serde_json::json!({ "command": command })),
            Some("ok"),
        )],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-work-1"));
    click(cx, window, "chat-work-1");
    wait_until(cx, |cx| shows(cx, window, "chat-command-1"));
    let shown = value_of(cx, window, "chat-command-1").unwrap_or_default();
    assert!(
        shown.lines().any(|line| line == "from pathlib import Path"),
        "a heredoc's own lines are in the body, not only in the tooltip: {shown:?}"
    );
    crate::tests::sidebar::layout::hover_row(cx, window, "chat-command-1");
    wait_until(cx, |cx| shows(cx, window, "chat-command-1-copy"));
    click(cx, window, "chat-command-1-copy");
    assert_eq!(
        cx.read_from_clipboard()
            .and_then(|item| item.text())
            .as_deref(),
        Some(command),
        "the command's own Copy copies it whole"
    );
}

#[gpui::test]
fn a_group_and_its_first_step_name_their_own_nodes(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_busy_chat(cx, Vec::new());
    let start = now(cx).0 - 28_000;
    emit(
        cx,
        Event {
            thread_id: ThreadId("thr_chat".into()),
            seq: 1,
            at: Timestamp(start),
            kind: EventKind::TurnStarted,
        },
    );
    emit(
        cx,
        Event {
            thread_id: ThreadId("thr_chat".into()),
            seq: 2,
            at: Timestamp(start),
            kind: call_again("t1", "cargo t", ToolStatus::InProgress),
        },
    );
    emit(
        cx,
        Event {
            thread_id: ThreadId("thr_chat".into()),
            seq: 3,
            at: Timestamp(start + 28_000),
            kind: call_again("t1", "cargo t", ToolStatus::Completed),
        },
    );
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "chat-turn-2"));
    click(cx, window, "chat-turn-2");
    wait_until(cx, |cx| shows(cx, window, "chat-work-2"));
    assert!(
        shows(cx, window, "chat-row-turn-meta-2"),
        "the group's own time is a node of its own"
    );
    assert_eq!(
        value_of(cx, window, "chat-row-turn-meta-2").as_deref(),
        Some("28 s"),
        "the group still says how long it has run"
    );
    assert_eq!(
        value_of(cx, window, "chat-row-meta-2").as_deref(),
        Some("28 s"),
        "the first step keeps its own number, and the group does not take it"
    );
}

#[gpui::test]
fn a_long_command_is_cut_on_a_word_at_the_narrowest_row(cx: &mut TestAppContext) {
    let command = "cargo test --workspace --locked --all-targets";
    let (window, _data) = chat_window(cx, Vec::new());
    cx.simulate_window_resize(window, gpui::size(gpui::px(480.), gpui::px(600.)));
    cx.run_until_parked();
    let start = now(cx).0 - 1_000;
    emit(
        cx,
        Event {
            thread_id: ThreadId("thr_chat".into()),
            seq: 1,
            at: Timestamp(start),
            kind: call_again("t1", command, ToolStatus::InProgress),
        },
    );
    // The row is cut to the width the list reported at its last paint, which the resize moves.
    wait_until(cx, |cx| shows(cx, window, "chat-work-1"));
    wait_until(cx, |cx| label(cx, window, "chat-work-1").contains('…'));
    assert_eq!(
        label(cx, window, "chat-work-1"),
        "Running command cargo test --workspace --locked… busy",
        "a title wider than the narrowest row is cut on a word there, not at the row's edge"
    );
}

// The width of a title at the row's own type: the theme's mono face at the small size.
fn mono_width(cx: &mut TestAppContext, window: AnyWindowHandle, text: &str) -> f32 {
    cx.update_window(window, |_, window, cx| {
        let run = gpui::TextRun {
            len: text.len(),
            font: gpui::Font {
                family: cx.theme().mono_font_family.clone(),
                ..Default::default()
            },
            color: gpui::black(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let size = gpui::px(crate::theme::type_caption(cx));
        window
            .text_system()
            .shape_line(gpui::SharedString::from(text), size, &[run], None)
            .width()
            .as_f32()
    })
    .unwrap()
}

#[gpui::test]
fn the_painted_title_keeps_the_cut_titles_whole_width(cx: &mut TestAppContext) {
    // The widest right-hand slot: `busy`, the span and the exit word at once.
    let command = "cargo test --workspace --locked --all-targets";
    let (window, _data) = chat_window(cx, Vec::new());
    cx.simulate_window_resize(window, gpui::size(gpui::px(480.), gpui::px(600.)));
    let end = now(cx).0;
    emit(
        cx,
        Event {
            thread_id: ThreadId("thr_chat".into()),
            seq: 1,
            at: Timestamp(end - 28_000),
            kind: tool(
                "t1",
                ToolKind::Execute,
                ToolStatus::InProgress,
                "Ran command",
                Some(serde_json::json!({ "command": command })),
                None,
            ),
        },
    );
    emit(
        cx,
        Event {
            thread_id: ThreadId("thr_chat".into()),
            seq: 2,
            at: Timestamp(end),
            kind: tool(
                "t1",
                ToolKind::Execute,
                ToolStatus::InProgress,
                "Ran command",
                Some(serde_json::json!({ "command": command })),
                Some("one\nexit code 0"),
            ),
        },
    );
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "chat-row-title-1"));
    let name = label(cx, window, "chat-work-1");
    let title = name
        .strip_prefix("Running command ")
        .and_then(|rest| rest.strip_suffix(" busy"))
        .unwrap_or_default();
    let painted = bounds_of(cx, window, "chat-row-title-1");
    let shaped = mono_width(cx, window, title);
    assert!(
        (painted.size.width.as_f32() - shaped).abs() < 1.,
        "the row paints the whole title its name says ({title:?}: {} points, shaped {shaped}) and \
         does not halve its last word again, at the narrowest row with the widest slot",
        painted.size.width.as_f32()
    );
    let word = bounds_of(cx, window, "chat-row-word-1");
    assert!(
        painted.origin.x + painted.size.width <= word.origin.x,
        "the title ends before the state word's own slot"
    );
    assert_eq!(
        name, "Running command cargo test --workspace… busy",
        "the cut gives the worst slot its room, and the label, the state word and the time stay whole"
    );
}

fn assert_row_truncates_title_tightly(
    cx: &mut TestAppContext,
    density: &str,
    look: kg_domain::Look,
) {
    let command =
        "/Users/someone/projects/kagan/target/debug/deps/chat_rows_9f8e7d6c5b4a_extra_long_target";
    let row_gap = f32::from(look.space.sm);
    let (window, _data) = chat_window(cx, Vec::new());
    cx.update(|cx| {
        crate::theme::set_look_for_test(look, cx);
    });
    cx.simulate_window_resize(window, gpui::size(gpui::px(480.), gpui::px(600.)));
    let end = now(cx).0;
    emit(
        cx,
        Event {
            thread_id: ThreadId("thr_chat".into()),
            seq: 1,
            at: Timestamp(end - 28_000),
            kind: tool(
                "t1",
                ToolKind::Execute,
                ToolStatus::InProgress,
                "Ran command",
                Some(serde_json::json!({ "command": command })),
                None,
            ),
        },
    );
    emit(
        cx,
        Event {
            thread_id: ThreadId("thr_chat".into()),
            seq: 2,
            at: Timestamp(end),
            kind: tool(
                "t1",
                ToolKind::Execute,
                ToolStatus::InProgress,
                "Ran command",
                Some(serde_json::json!({ "command": command })),
                Some("one\nexit code 0"),
            ),
        },
    );
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "chat-row-title-1"));
    let name = label(cx, window, "chat-work-1");
    let title = name
        .strip_prefix("Running command ")
        .and_then(|rest| rest.strip_suffix(" busy"))
        .unwrap_or_default();
    assert!(
        title.ends_with('…'),
        "{density} density still truncates the long command: {name:?}"
    );
    let painted = bounds_of(cx, window, "chat-row-title-1");
    let shaped = mono_width(cx, window, title);
    assert!(
        (painted.size.width.as_f32() - shaped).abs() < 1.,
        "{density} density paints the whole cut title ({title:?}: {} points, shaped {shaped})",
        painted.size.width.as_f32()
    );
    let word = bounds_of(cx, window, "chat-row-word-1");
    let available = (word.origin.x - painted.origin.x).as_f32()
        - row_gap
        - crate::design::geometry::chat::SLOT_PAD;
    assert!(
        painted.size.width.as_f32() <= available + 0.5,
        "{density} density keeps the title clear of the state word ({} > {available})",
        painted.size.width.as_f32()
    );
    let longer = crate::kagan::chat::cut(command, title.chars().count() + 1);
    let longer_width = mono_width(cx, window, &longer);
    assert!(
        longer_width > available,
        "{density} density cut is tight: one more character ({longer:?}, {longer_width}pt) would overflow {available}pt"
    );
}

#[gpui::test]
fn a_row_truncates_its_title_to_fit_its_layout_at_compact_density(cx: &mut TestAppContext) {
    assert_row_truncates_title_tightly(
        cx,
        "compact",
        kg_domain::Look {
            row: 21,
            control: 18,
            space: kg_domain::Space {
                xs: 3,
                sm: 6,
                md: 9,
                lg: 12,
                xl: 18,
                xxl: 21,
            },
            ..kg_domain::Look::default()
        },
    );
}

#[gpui::test]
fn a_row_truncates_its_title_to_fit_its_layout_at_roomy_density(cx: &mut TestAppContext) {
    assert_row_truncates_title_tightly(
        cx,
        "roomy",
        kg_domain::Look {
            row: 35,
            control: 30,
            space: kg_domain::Space {
                xs: 5,
                sm: 10,
                md: 15,
                lg: 20,
                xl: 30,
                xxl: 35,
            },
            ..kg_domain::Look::default()
        },
    );
}

// A step sits inside its group's body: the cut must use the row's own room, never the
// transcript's, or the row's edge halves the last word the name kept.
#[gpui::test]
fn a_step_keeps_the_whole_title_its_group_leaves_room_for(cx: &mut TestAppContext) {
    let command = "/Users/someone/projects/kagan/target/debug/deps/chat_rows-9f8e7d6c5b4a --exact";
    let (window, _data) = chat_window(cx, Vec::new());
    cx.simulate_window_resize(window, gpui::size(gpui::px(480.), gpui::px(600.)));
    let at = now(cx);
    emit(
        cx,
        Event {
            thread_id: ThreadId("thr_chat".into()),
            seq: 1,
            at,
            kind: EventKind::TurnStarted,
        },
    );
    emit(
        cx,
        Event {
            thread_id: ThreadId("thr_chat".into()),
            seq: 2,
            at,
            kind: call_again("t1", command, ToolStatus::InProgress),
        },
    );
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "chat-turn-2"));
    click(cx, window, "chat-turn-2");
    wait_until(cx, |cx| shows(cx, window, "chat-work-2"));
    wait_until(cx, |cx| label(cx, window, "chat-work-2").contains('…'));
    let name = label(cx, window, "chat-work-2");
    let title = name
        .strip_prefix("Running command ")
        .and_then(|rest| rest.strip_suffix(" busy"))
        .unwrap_or_default();
    let painted = bounds_of(cx, window, "chat-row-title-2");
    let shaped = mono_width(cx, window, title);
    assert!(
        (painted.size.width.as_f32() - shaped).abs() < 1.,
        "the step paints the whole title its name says ({title:?}: {} points, shaped {shaped}) and \
         does not halve its last word again, 24 points inside the width the cut assumed",
        painted.size.width.as_f32()
    );
}

// A bundle inside a group adds 12 more points, so its steps sit 36 in.
#[gpui::test]
fn a_steps_title_fits_the_bundle_in_its_group(cx: &mut TestAppContext) {
    let path = "/Users/someone/projects/kagan/crates/ui/src/tests/kagan/chat_helpers.rs";
    let read = |id: &str| {
        tool(
            id,
            ToolKind::Read,
            ToolStatus::Completed,
            "Read file",
            Some(serde_json::json!({ "file_path": path })),
            Some("one"),
        )
    };
    let (window, _data) = chat_window(cx, vec![EventKind::TurnStarted, read("t1"), read("t2")]);
    cx.simulate_window_resize(window, gpui::size(gpui::px(480.), gpui::px(600.)));
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "chat-turn-2"));
    click(cx, window, "chat-turn-2");
    wait_until(cx, |cx| shows(cx, window, "chat-bundle-2"));
    click(cx, window, "chat-bundle-2");
    wait_until(cx, |cx| shows(cx, window, "chat-work-2"));
    wait_until(cx, |cx| label(cx, window, "chat-work-2").contains('…'));
    let name = label(cx, window, "chat-work-2");
    let title = name.strip_prefix("Read file ").unwrap_or_default();
    let painted = bounds_of(cx, window, "chat-row-title-2");
    let shaped = mono_width(cx, window, title);
    assert!(
        (painted.size.width.as_f32() - shaped).abs() < 1.,
        "the read paints the whole path its name says ({title:?}: {} points, shaped {shaped}) and \
         does not halve its last word again, 36 points inside the width the cut assumed",
        painted.size.width.as_f32()
    );
}

#[gpui::test]
fn a_rows_body_starts_on_the_label_own_spine(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat_with(
        cx,
        vec![tool(
            "t1",
            ToolKind::Execute,
            ToolStatus::Completed,
            "Ran command",
            Some(serde_json::json!({ "command": "ls" })),
            Some("one"),
        )],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-work-1"));
    click(cx, window, "chat-work-1");
    wait_until(cx, |cx| shows(cx, window, "chat-work-body-1"));
    let row = bounds_of(cx, window, "chat-work-1").origin.x;
    let body = bounds_of(cx, window, "chat-work-body-1").origin.x;
    assert_eq!(
        (body - row).as_f32(),
        24.,
        "the body's words start on the label's own spine, 16 of slot and 8 of gap"
    );
}

// A `kg ui` step, through the same dispatch the driver sends.
fn ui(cx: &mut TestAppContext, op: UiOp) {
    let task = cx.update(|cx| kg_core::Workspace::dispatch(Op::Ui(op), cx));
    cx.foreground_executor().block_test(task).unwrap();
}

fn commands() -> EventKind {
    EventKind::Commands {
        commands: vec![
            ThreadCommand {
                name: "compact".into(),
                description: "Summarise the conversation".into(),
                hint: Some("What should it keep?".into()),
            },
            ThreadCommand {
                name: "review".into(),
                description: "Review the changes".into(),
                hint: None,
            },
        ],
    }
}

#[gpui::test]
fn a_slash_lists_the_agents_commands_and_enter_picks_one(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_running_chat(cx, vec![commands()]);
    wait_until(cx, |cx| shows(cx, window, "chat-prompt"));
    ui(
        cx,
        UiOp::Type {
            text: "/".into(),
            window: 0,
        },
    );
    wait_until(cx, |cx| shows(cx, window, "chat-command-row-compact"));
    assert!(
        shows(cx, window, "chat-picker-group-commands"),
        "the rows sit under their group's name"
    );
    assert_eq!(
        bounds_of(cx, window, "chat-picker-overlay").size.width,
        bounds_of(cx, window, "chat-box").size.width,
        "the card is as wide as the box it opens over"
    );
    assert!(shows(cx, window, "chat-command-row-review"));
    assert!(
        label(cx, window, "chat-command-row-compact").contains("compact"),
        "the row is the command's name, so a reader hears it"
    );
    assert_eq!(
        label(cx, window, "chat-command-hint-compact"),
        "What should it keep?",
        "the agent's hint for the command sits at the row's right end"
    );

    ui(
        cx,
        UiOp::Type {
            text: "co".into(),
            window: 0,
        },
    );
    wait_until(cx, |cx| !shows(cx, window, "chat-command-row-review"));
    assert!(shows(cx, window, "chat-command-row-compact"));
    assert_eq!(
        value_of(cx, window, "chat-picker-count").as_deref(),
        Some("1 of 2")
    );

    ui(
        cx,
        UiOp::Key {
            keystroke: "enter".into(),
            window: 0,
        },
    );
    wait_until(cx, |cx| !shows(cx, window, "chat-picker-overlay"));
    assert_eq!(
        value_of(cx, window, "chat-prompt").as_deref(),
        Some("/compact "),
        "the picked token replaces the one typed, with a space after it"
    );
    assert_eq!(
        hint_of(cx, window, "chat-prompt").as_deref(),
        Some("What should it keep?"),
        "the command's own hint is the box's hint"
    );
    assert!(shows(cx, window, "chat-note"));
}

// A list longer than the card scrolls, so the pick never leaves the card it was chosen in.
#[gpui::test]
fn the_pick_scrolls_into_the_card_when_the_list_is_long(cx: &mut TestAppContext) {
    let many = EventKind::Commands {
        commands: (1..=20)
            .map(|index| ThreadCommand {
                name: format!("c{index:02}"),
                description: format!("Command {index}"),
                hint: None,
            })
            .collect(),
    };
    let (_kagan, window, _data) = show_running_chat(cx, vec![many]);
    wait_until(cx, |cx| shows(cx, window, "chat-prompt"));
    ui(
        cx,
        UiOp::Type {
            text: "/".into(),
            window: 0,
        },
    );
    wait_until(cx, |cx| shows(cx, window, "chat-command-row-c01"));
    assert!(
        !shows(cx, window, "chat-command-row-c14"),
        "the fourteenth row starts below the card"
    );
    for _ in 0..13 {
        ui(
            cx,
            UiOp::Key {
                keystroke: "down".into(),
                window: 0,
            },
        );
    }
    wait_until(cx, |cx| shows(cx, window, "chat-command-row-c14"));
    let row = bounds_of(cx, window, "chat-command-row-c14");
    let card = bounds_of(cx, window, "chat-picker-overlay");
    assert!(
        row.origin.y >= card.origin.y
            && row.origin.y + row.size.height <= card.origin.y + card.size.height,
        "the pick sits inside the card: row {row:?} off card {card:?}"
    );
}

// A pick after the caret moved replaces the whole token, not only the part before the caret.
#[gpui::test]
fn a_pick_replaces_the_whole_token_after_the_caret_moved(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_running_chat(cx, vec![commands()]);
    wait_until(cx, |cx| shows(cx, window, "chat-prompt"));
    ui(
        cx,
        UiOp::Type {
            text: "/com".into(),
            window: 0,
        },
    );
    wait_until(cx, |cx| shows(cx, window, "chat-command-row-compact"));
    ui(
        cx,
        UiOp::Key {
            keystroke: "left".into(),
            window: 0,
        },
    );
    ui(
        cx,
        UiOp::Type {
            text: "p".into(),
            window: 0,
        },
    );
    ui(
        cx,
        UiOp::Key {
            keystroke: "enter".into(),
            window: 0,
        },
    );
    assert_eq!(
        value_of(cx, window, "chat-prompt").as_deref(),
        Some("/compact "),
        "the pick takes the tail after the caret with it"
    );
}

// A click picks, and the box keeps the keyboard, so the next key is typed.
#[gpui::test]
fn a_click_pick_keeps_the_keyboard_in_the_box(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_running_chat(cx, vec![commands()]);
    wait_until(cx, |cx| shows(cx, window, "chat-prompt"));
    ui(
        cx,
        UiOp::Type {
            text: "/".into(),
            window: 0,
        },
    );
    wait_until(cx, |cx| shows(cx, window, "chat-command-row-review"));
    ui(
        cx,
        UiOp::Click {
            element_id: "chat-command-row-review".into(),
            within: None,
            window: 0,
        },
    );
    wait_until(cx, |cx| !shows(cx, window, "chat-picker-overlay"));
    ui(
        cx,
        UiOp::Type {
            text: "now".into(),
            window: 0,
        },
    );
    assert_eq!(
        value_of(cx, window, "chat-prompt").as_deref(),
        Some("/review now"),
        "the click left the keyboard in the box"
    );
}

// With nothing to pick, Enter is the box's: the list closes and the words are sent.
#[gpui::test]
fn enter_goes_to_the_box_when_no_row_matches(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_running_chat(cx, vec![commands()]);
    wait_until(cx, |cx| shows(cx, window, "chat-prompt"));
    ui(
        cx,
        UiOp::Type {
            text: "/zzz".into(),
            window: 0,
        },
    );
    wait_until(cx, |cx| shows(cx, window, "chat-picker-empty"));
    ui(
        cx,
        UiOp::Key {
            keystroke: "enter".into(),
            window: 0,
        },
    );
    wait_until(cx, |cx| !shows(cx, window, "chat-picker-overlay"));
}

#[gpui::test]
fn escape_closes_the_command_list_and_keeps_the_draft(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_running_chat(cx, vec![commands()]);
    wait_until(cx, |cx| shows(cx, window, "chat-prompt"));
    ui(
        cx,
        UiOp::Type {
            text: "/".into(),
            window: 0,
        },
    );
    wait_until(cx, |cx| shows(cx, window, "chat-command-row-compact"));
    ui(
        cx,
        UiOp::Key {
            keystroke: "escape".into(),
            window: 0,
        },
    );
    wait_until(cx, |cx| !shows(cx, window, "chat-picker-overlay"));
    assert_eq!(value_of(cx, window, "chat-prompt").as_deref(), Some("/"));
}

// A chat in a git folder: one tracked file, a nested one with a space, an untracked one, and one
// git ignores.
fn file_chat(cx: &mut TestAppContext) -> (AnyWindowHandle, tempfile::TempDir) {
    let (_kagan, window, data) = open(cx);
    let worktree = data.path().join("worktree");
    std::fs::create_dir_all(&worktree).unwrap();
    git(&worktree, &["init", "--quiet"]);
    std::fs::write(worktree.join(".gitignore"), "secret.txt\n").unwrap();
    std::fs::write(worktree.join("src.rs"), "fn main() {}\n").unwrap();
    std::fs::create_dir_all(worktree.join("docs")).unwrap();
    std::fs::write(worktree.join("docs/guide.md"), "").unwrap();
    std::fs::write(worktree.join("docs/release notes.md"), "").unwrap();
    git(&worktree, &["add", "."]);
    git(&worktree, &["commit", "--quiet", "-m", "first"]);
    std::fs::write(worktree.join("new.rs"), "").unwrap();
    std::fs::write(worktree.join("secret.txt"), "").unwrap();
    let id = seed_thread_in(
        data.path(),
        Some(kg_domain::EnvironmentId("env_chat".into())),
        Vec::new(),
    );
    kg_store::Store::open(data.path().join("kagan.sqlite3"))
        .unwrap()
        .set_thread_status(&id, ThreadStatus::Active, Timestamp(2))
        .unwrap();
    reveal(cx, window, &id);
    wait_until(cx, |cx| shows(cx, window, "chat-prompt"));
    (window, data)
}

#[gpui::test]
fn an_at_lists_the_folders_files_without_the_ignored_one(cx: &mut TestAppContext) {
    let (window, _data) = file_chat(cx);
    ui(
        cx,
        UiOp::Type {
            text: "@".into(),
            window: 0,
        },
    );
    wait_until(cx, |cx| shows(cx, window, "chat-file-row-new.rs"));
    assert!(
        shows(cx, window, "chat-file-row-new.rs"),
        "an untracked file git does not ignore is offered"
    );
    assert!(
        !shows(cx, window, "chat-file-row-secret.txt"),
        "an ignored file is not"
    );
    assert!(
        shows(cx, window, "chat-folder-row-docs/"),
        "the folder a file sits in is offered before the files"
    );

    ui(
        cx,
        UiOp::Type {
            text: "src".into(),
            window: 0,
        },
    );
    wait_until(cx, |cx| !shows(cx, window, "chat-file-row-new.rs"));
    ui(
        cx,
        UiOp::Key {
            keystroke: "enter".into(),
            window: 0,
        },
    );
    assert_eq!(
        value_of(cx, window, "chat-prompt").as_deref(),
        Some("@src.rs ")
    );
}

// A folder is a mention too, and the folder comes before the files it holds; a path with a space
// reads bare in the list, and only the token it inserts is quoted.
#[gpui::test]
fn a_folder_and_a_path_with_a_space_are_mentions(cx: &mut TestAppContext) {
    let (window, _data) = file_chat(cx);
    ui(
        cx,
        UiOp::Type {
            text: "@docs".into(),
            window: 0,
        },
    );
    wait_until(cx, |cx| shows(cx, window, "chat-folder-row-docs/"));
    assert!(shows(cx, window, "chat-file-row-docs/guide.md"));
    ui(
        cx,
        UiOp::Key {
            keystroke: "enter".into(),
            window: 0,
        },
    );
    assert_eq!(
        value_of(cx, window, "chat-prompt").as_deref(),
        Some("@docs/ ")
    );

    ui(
        cx,
        UiOp::Type {
            text: "@release".into(),
            window: 0,
        },
    );
    wait_until(cx, |cx| {
        shows(cx, window, "chat-file-row-docs/release notes.md")
    });
    assert_eq!(
        label(cx, window, "chat-file-row-docs/release notes.md"),
        "docs/release notes.md"
    );
    ui(
        cx,
        UiOp::Key {
            keystroke: "enter".into(),
            window: 0,
        },
    );
    assert_eq!(
        value_of(cx, window, "chat-prompt").as_deref(),
        Some("@docs/ @\"docs/release notes.md\" ")
    );
}

// `@` names the project's threads and the projects before the folder's files, and a thread is
// named by the id the agent reads it with.
#[gpui::test]
fn an_at_lists_the_threads_and_the_projects_before_the_files(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let parent = seed_thread(data.path(), Vec::new());
    seed_child(
        data.path(),
        &parent,
        "thr_child",
        "Fix the picker",
        ThreadStatus::Idle,
    );
    kg_store::Store::open(data.path().join("kagan.sqlite3"))
        .unwrap()
        .set_thread_status(&parent, ThreadStatus::Active, Timestamp(2))
        .unwrap();
    reveal(cx, window, &parent);
    wait_until(cx, |cx| shows(cx, window, "chat-prompt"));
    ui(
        cx,
        UiOp::Type {
            text: "@".into(),
            window: 0,
        },
    );
    wait_until(cx, |cx| shows(cx, window, "chat-thread-row-thr_child"));
    assert!(shows(cx, window, "chat-picker-group-threads"));
    assert!(shows(cx, window, "chat-picker-group-projects"));
    assert_eq!(
        label(cx, window, "chat-thread-row-thr_child"),
        "Fix the picker"
    );
    assert_eq!(
        label(cx, window, "chat-thread-badge-thr_child"),
        "child thread"
    );
    assert!(shows(cx, window, "chat-project-row-prj_kagan"));
    ui(
        cx,
        UiOp::Key {
            keystroke: "enter".into(),
            window: 0,
        },
    );
    wait_until(cx, |cx| shows(cx, window, "chat-thread-refs"));
    assert_eq!(
        value_of(cx, window, "chat-prompt").as_deref(),
        Some(""),
        "the child thread becomes a structured pill, not raw @thread text"
    );
    assert!(
        shows(cx, window, "chat-thread-ref-0"),
        "the picked thread draws its pill above the box"
    );
}

// The caret at the trigger itself is not in the token: Enter keeps the draft and closes the list
// rather than reading a query from before the trigger.
#[gpui::test]
fn enter_at_the_trigger_keeps_the_draft_and_closes_the_list(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_running_chat(cx, vec![commands()]);
    wait_until(cx, |cx| shows(cx, window, "chat-prompt"));
    ui(
        cx,
        UiOp::Type {
            text: "/".into(),
            window: 0,
        },
    );
    wait_until(cx, |cx| shows(cx, window, "chat-command-row-compact"));
    ui(
        cx,
        UiOp::Key {
            keystroke: "home".into(),
            window: 0,
        },
    );
    ui(
        cx,
        UiOp::Key {
            keystroke: "enter".into(),
            window: 0,
        },
    );
    wait_until(cx, |cx| !shows(cx, window, "chat-picker-overlay"));
    assert_eq!(value_of(cx, window, "chat-prompt").as_deref(), Some("/"));
}

#[gpui::test]
fn escape_at_the_trigger_keeps_the_draft_and_the_app(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_running_chat(cx, vec![commands()]);
    wait_until(cx, |cx| shows(cx, window, "chat-prompt"));
    ui(
        cx,
        UiOp::Type {
            text: "/".into(),
            window: 0,
        },
    );
    wait_until(cx, |cx| shows(cx, window, "chat-command-row-compact"));
    ui(
        cx,
        UiOp::Key {
            keystroke: "home".into(),
            window: 0,
        },
    );
    ui(
        cx,
        UiOp::Key {
            keystroke: "escape".into(),
            window: 0,
        },
    );
    wait_until(cx, |cx| !shows(cx, window, "chat-picker-overlay"));
    assert_eq!(value_of(cx, window, "chat-prompt").as_deref(), Some("/"));
}

// An agent's hint can be longer than the row: it is cut, and the command's name keeps its room.
#[gpui::test]
fn a_long_agent_hint_keeps_the_name_in_its_row(cx: &mut TestAppContext) {
    let hint = "a very long hint that should not push the name out of the row or paint outside it, and it keeps going for a while yet";
    let long = EventKind::Commands {
        commands: vec![ThreadCommand {
            name: "hint-heavy".into(),
            description: "A command with a long hint".into(),
            hint: Some(hint.into()),
        }],
    };
    let (_kagan, window, _data) = show_running_chat(cx, vec![long]);
    wait_until(cx, |cx| shows(cx, window, "chat-prompt"));
    ui(
        cx,
        UiOp::Type {
            text: "/".into(),
            window: 0,
        },
    );
    wait_until(cx, |cx| shows(cx, window, "chat-command-row-hint-heavy"));
    let row = bounds_of(cx, window, "chat-command-row-hint-heavy");
    let hint = bounds_of(cx, window, "chat-command-hint-hint-heavy");
    assert!(
        hint.size.width.as_f32() <= row.size.width.as_f32(),
        "the hint is no wider than its row: {hint:?} in {row:?}"
    );
    assert!(
        (hint.right() - row.right()).as_f32() <= 0.5,
        "the hint stays inside the card's edge: {hint:?} in {row:?}"
    );
    let name = bounds_of(cx, window, "chat-command-name-hint-heavy");
    assert!(
        name.size.width.as_f32() > 0.,
        "the command's name keeps its width: {name:?}"
    );
}

// One panel at a time: a chip's menu takes the place of the list open over the box.
#[gpui::test]
fn a_chip_menu_closes_the_list_it_opens_over(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_running_chat(
        cx,
        vec![
            commands(),
            mode("default", &[("default", "Ask"), ("plan", "Plan")]),
        ],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-option-mode"));
    ui(
        cx,
        UiOp::Type {
            text: "/".into(),
            window: 0,
        },
    );
    wait_until(cx, |cx| shows(cx, window, "chat-command-row-compact"));
    click(cx, window, "chat-option-mode");
    wait_until(cx, |cx| shows(cx, window, "chat-option-mode-plan"));
    assert!(
        !shows(cx, window, "chat-picker-overlay"),
        "the menu is the one panel open"
    );
}

// The model popover is a panel too: a list open over the box goes with it.
#[gpui::test]
fn a_searchable_option_overlay_closes_the_list_it_opens_over(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_running_chat(
        cx,
        vec![
            commands(),
            model("m0", &[("m0", "Model 0"), ("m1", "Model 1")]),
        ],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-model-chip"));
    ui(
        cx,
        UiOp::Type {
            text: "/".into(),
            window: 0,
        },
    );
    wait_until(cx, |cx| shows(cx, window, "chat-command-row-compact"));
    click(cx, window, "chat-model-chip");
    wait_until(cx, |cx| shows(cx, window, "chat-option-overlay"));
    assert!(
        !shows(cx, window, "chat-picker-overlay"),
        "the overlay is the one panel open"
    );
}

// The permission card is the one thing to do, so a list open over the box goes with it.
#[gpui::test]
fn a_question_card_closes_the_list_it_takes_the_place_of(cx: &mut TestAppContext) {
    let (_kagan, window, data) = show_running_chat(cx, vec![commands()]);
    let id = ThreadId("thr_chat".into());
    wait_until(cx, |cx| shows(cx, window, "chat-prompt"));
    ui(
        cx,
        UiOp::Type {
            text: "/".into(),
            window: 0,
        },
    );
    wait_until(cx, |cx| shows(cx, window, "chat-command-row-compact"));
    let asked = PendingInteraction {
        id: PendingInteractionId("pn_2".into()),
        thread_id: id.clone(),
        title: "opencode wants to run a command".into(),
        options: permission_options(),
        fields: None,
        detail: None,
        other: false,
        created_at: Timestamp(2),
    };
    kg_store::Store::open(data.path().join("kagan.sqlite3"))
        .unwrap()
        .put_pending_interaction(&asked)
        .unwrap();
    // An event for the thread is what makes the attention list read it, as a live permission is.
    emit(
        cx,
        Event {
            thread_id: id,
            seq: 9,
            at: Timestamp(2),
            kind: commands(),
        },
    );
    wait_until(cx, |cx| shows(cx, window, "chat-approval-pn_2"));
    assert!(
        !shows(cx, window, "chat-picker-overlay"),
        "the card is the one panel open"
    );
}

// The `+` menu is a panel too: a list open over the box goes with it.
#[gpui::test]
fn the_attach_menu_closes_the_list_it_opens_over(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_running_chat(cx, vec![commands()]);
    wait_until(cx, |cx| shows(cx, window, "chat-prompt"));
    ui(
        cx,
        UiOp::Type {
            text: "/".into(),
            window: 0,
        },
    );
    wait_until(cx, |cx| shows(cx, window, "chat-command-row-compact"));
    click(cx, window, "chat-attach");
    wait_until(cx, |cx| shows(cx, window, "chat-attach-files"));
    assert!(
        !shows(cx, window, "chat-picker-overlay"),
        "the menu is the one panel open"
    );
}

// The sheet and the command list take the keyboard too, so the model card leaves with them.
#[gpui::test]
fn the_command_panels_close_the_model_card_they_open_over(cx: &mut TestAppContext) {
    let (_kagan, window, _data) =
        show_running_chat(cx, vec![described_model("opus", SEARCHABLE_MODELS)]);
    wait_until(cx, |cx| shows(cx, window, "chat-model-chip"));
    for (action, panel) in [
        ("OpenCommandList", "command-list"),
        ("ShortcutSheet", "shortcut-sheet"),
    ] {
        click(cx, window, "chat-model-chip");
        wait_until(cx, |cx| shows(cx, window, "chat-option-row-model-opus"));
        cx.simulate_keystrokes(window, &chord(action));
        cx.run_until_parked();
        assert!(shows(cx, window, panel), "{panel} did not open");
        assert!(
            !shows(cx, window, "chat-option-row-model-opus"),
            "{panel} left the model card open"
        );
        press_key(cx, window, "escape");
        cx.run_until_parked();
    }
}

// A list cut at the card's cap says how many rows it holds, so a short view never reads as all.
#[gpui::test]
fn the_count_line_says_how_many_of_a_long_list_show(cx: &mut TestAppContext) {
    let many = EventKind::Commands {
        commands: (1..=20)
            .map(|index| ThreadCommand {
                name: format!("c{index:02}"),
                description: format!("Command {index}"),
                hint: None,
            })
            .collect(),
    };
    let (_kagan, window, _data) = show_running_chat(cx, vec![many]);
    wait_until(cx, |cx| shows(cx, window, "chat-prompt"));
    ui(
        cx,
        UiOp::Type {
            text: "/".into(),
            window: 0,
        },
    );
    wait_until(cx, |cx| shows(cx, window, "chat-command-row-c01"));
    assert_eq!(
        value_of(cx, window, "chat-picker-count").as_deref(),
        Some("20 commands, 9 shown"),
        "the card shows nine of the twenty rows, and says so"
    );
}

// Tab picks the highlighted command, as Enter does.
#[gpui::test]
fn tab_picks_the_command_too(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_running_chat(cx, vec![commands()]);
    wait_until(cx, |cx| shows(cx, window, "chat-prompt"));
    ui(
        cx,
        UiOp::Type {
            text: "/".into(),
            window: 0,
        },
    );
    wait_until(cx, |cx| shows(cx, window, "chat-command-row-compact"));
    ui(
        cx,
        UiOp::Key {
            keystroke: "tab".into(),
            window: 0,
        },
    );
    wait_until(cx, |cx| !shows(cx, window, "chat-picker-overlay"));
    assert_eq!(
        value_of(cx, window, "chat-prompt").as_deref(),
        Some("/compact ")
    );
}

// A later command list from the agent refreshes a list already open.
#[gpui::test]
fn a_later_command_list_refreshes_the_open_one(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_running_chat(cx, vec![commands()]);
    let id = ThreadId("thr_chat".into());
    wait_until(cx, |cx| shows(cx, window, "chat-prompt"));
    ui(
        cx,
        UiOp::Type {
            text: "/".into(),
            window: 0,
        },
    );
    wait_until(cx, |cx| shows(cx, window, "chat-command-row-compact"));
    emit(
        cx,
        Event {
            thread_id: id,
            seq: 9,
            at: Timestamp(2),
            kind: EventKind::Commands {
                commands: vec![ThreadCommand {
                    name: "new-one".into(),
                    description: "Arrived while the list was open".into(),
                    hint: None,
                }],
            },
        },
    );
    wait_until(cx, |cx| shows(cx, window, "chat-command-row-new-one"));
    assert!(
        !shows(cx, window, "chat-command-row-compact"),
        "the open list is the newest command list, not the one it opened with"
    );
}

// A folder git lists nothing in explains its missing Files group instead of leaving it out.
fn plain_folder_chat(cx: &mut TestAppContext) -> (AnyWindowHandle, tempfile::TempDir) {
    let (_kagan, window, data) = open(cx);
    std::fs::create_dir_all(data.path().join("worktree")).unwrap();
    let id = seed_thread_in(
        data.path(),
        Some(kg_domain::EnvironmentId("env_chat".into())),
        Vec::new(),
    );
    kg_store::Store::open(data.path().join("kagan.sqlite3"))
        .unwrap()
        .set_thread_status(&id, ThreadStatus::Active, Timestamp(2))
        .unwrap();
    reveal(cx, window, &id);
    wait_until(cx, |cx| shows(cx, window, "chat-prompt"));
    (window, data)
}

#[gpui::test]
fn an_at_in_a_folder_git_lists_nothing_says_so(cx: &mut TestAppContext) {
    let (window, _data) = plain_folder_chat(cx);
    ui(
        cx,
        UiOp::Type {
            text: "@".into(),
            window: 0,
        },
    );
    wait_until(cx, |cx| {
        label(cx, window, "chat-picker-empty") == "No files git lists here."
    });
    assert!(
        shows(cx, window, "chat-picker-group-projects"),
        "the groups a list still offers stay above the note"
    );
}

#[gpui::test]
fn a_sent_files_mention_reads_as_a_chip_in_the_transcript(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat_with(
        cx,
        vec![EventKind::Message {
            role: Role::User,
            text: "summarise @notes.md and @thread:thr_child".into(),
            message_id: None,
            attachments: vec![
                kg_domain::Attachment::File {
                    name: "notes.md".into(),
                    uri: "file:///worktree/notes.md".into(),
                    mime_type: None,
                    size: 0,
                },
                kg_domain::Attachment::Mention {
                    of: kg_domain::MentionOf::Thread,
                    name: "Fix the picker".into(),
                    uri: "kg://thread/thr_child".into(),
                },
            ],
        }],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-file-1-0"));
    assert_eq!(label(cx, window, "chat-file-1-0"), "File notes.md");
    wait_until(cx, |cx| shows(cx, window, "chat-thread-ref-1-0"));
    assert_eq!(
        label(cx, window, "chat-thread-ref-1-0"),
        "Deleted thread",
        "a thread the prompt names reads as a live pill, with a muted fallback when deleted"
    );
}

// A picked row changes only the words: the box's files stay with the draft it keeps.
#[gpui::test]
fn a_picked_mention_keeps_the_boxes_files(cx: &mut TestAppContext) {
    let (window, data) = file_chat(cx);
    let second = seed_sibling(data.path(), "thr_elsewhere");
    refresh(cx, &second);
    let file = data.path().join("worktree/notes.md");
    std::fs::write(&file, "note\n").unwrap();
    click(cx, window, "chat-attach");
    click(cx, window, "chat-attach-files");
    cx.simulate_path_prompt_response(move |_| Some(vec![file.clone()]));
    wait_until(cx, |cx| shows(cx, window, "chat-attach-item-0"));
    ui(
        cx,
        UiOp::Type {
            text: "@src".into(),
            window: 0,
        },
    );
    wait_until(cx, |cx| shows(cx, window, "chat-file-row-src.rs"));
    ui(
        cx,
        UiOp::Key {
            keystroke: "enter".into(),
            window: 0,
        },
    );
    wait_until(cx, |cx| {
        value_of(cx, window, "chat-prompt").as_deref() == Some("@src.rs ")
    });

    wait_until(cx, |cx| shows(cx, window, &format!("thread-{}", second.0)));
    click(cx, window, &format!("thread-{}", second.0));
    wait_until(cx, |cx| shows(cx, window, "chat-prompt"));
    wait_until(cx, |cx| shows(cx, window, "thread-thr_chat"));
    click(cx, window, "thread-thr_chat");
    wait_until(cx, |cx| shows(cx, window, "chat-prompt"));
    assert!(
        shows(cx, window, "chat-attach-item-0"),
        "the file came back with the draft the pick kept"
    );
}

#[gpui::test]
fn a_zero_byte_attachment_of_a_plain_path_is_a_card(cx: &mut TestAppContext) {
    let empty = Attachment::File {
        name: "empty.md".into(),
        uri: "/tmp/empty.md".into(),
        mime_type: None,
        size: 0,
    };
    let (_kagan, window, _data) = show_chat_with(
        cx,
        vec![EventKind::Message {
            role: Role::User,
            text: "see the card".into(),
            message_id: None,
            attachments: vec![empty],
        }],
    );
    wait_until(cx, |cx| {
        shows(cx, window, "chat-message-attachment-0-empty.md")
    });
    assert!(
        !shows(cx, window, "chat-file-1-0"),
        "an attached file is a card, not a named-file chip, even at zero bytes"
    );
}

#[gpui::test]
fn a_file_over_the_limit_is_refused_with_its_size(cx: &mut TestAppContext) {
    let (_kagan, window, data) = show_chat_with(cx, Vec::new());
    let file = data.path().join("huge.bin");
    std::fs::write(&file, vec![0_u8; 9 * 1024 * 1024]).unwrap();
    click(cx, window, "chat-attach");
    click(cx, window, "chat-attach-files");
    cx.simulate_path_prompt_response(move |_| Some(vec![file.clone()]));
    cx.run_until_parked();
    let notice = value_of(cx, window, "chat-note").unwrap_or_default();
    assert!(notice.contains("the limit is 8 MB"), "{notice}");
    assert!(!shows(cx, window, "chat-attach-item-0"));
}

#[gpui::test]
fn a_file_paste_attaches_it(cx: &mut TestAppContext) {
    let (_kagan, window, data) = show_chat_with(cx, Vec::new());
    let file = data.path().join("pasted.txt");
    std::fs::write(&file, "copied\n").unwrap();
    let item = ClipboardItem {
        entries: vec![gpui::ClipboardEntry::ExternalPaths(ExternalPaths(
            vec![file].into(),
        ))],
    };
    cx.update(|cx| cx.write_to_clipboard(item));
    click(cx, window, "chat-prompt");
    press_key(cx, window, "secondary-v");
    wait_until(cx, |cx| shows(cx, window, "chat-attach-item-0"));
    assert_eq!(
        value_of(cx, window, "chat-attach-item-0").as_deref(),
        Some("pasted.txt, 7 B")
    );
}

#[gpui::test]
fn a_long_name_ends_before_its_remove_control(cx: &mut TestAppContext) {
    let (_kagan, window, data) = show_chat_with(cx, Vec::new());
    let file = data
        .path()
        .join("this-is-a-very-long-file-name-that-keeps-going.txt");
    std::fs::write(&file, "hello\n").unwrap();
    click(cx, window, "chat-attach");
    click(cx, window, "chat-attach-files");
    cx.simulate_path_prompt_response(move |_| Some(vec![file.clone()]));
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "chat-attach-item-0"));
    let name = bounds_of(cx, window, "chat-attach-item-0-name");
    let remove = bounds_of(cx, window, "chat-attach-remove-0");
    assert!(
        name.origin.x + name.size.width <= remove.origin.x + gpui::px(0.5),
        "a long name is cut clear of the remove control"
    );
}

#[gpui::test]
fn a_pasted_image_over_the_limit_is_refused_in_the_box(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat_with(cx, Vec::new());
    let over = usize::try_from(kg_domain::ATTACHMENT_MAX_BYTES + 1).expect("a size that fits");
    let bytes = vec![0_u8; over];
    let image = Image::from_bytes(ImageFormat::Png, bytes);
    cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_image(&image)));
    click(cx, window, "chat-prompt");
    press_key(cx, window, "secondary-v");
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "chat-note"));
    let notice = value_of(cx, window, "chat-note").unwrap_or_default();
    assert!(notice.contains("the limit is 8 MB"), "{notice}");
    assert_eq!(
        label(cx, window, "chat-note"),
        "Needs",
        "a refused file leaves the box able to send, so it is a Need"
    );
    assert!(
        !shows(cx, window, "chat-attach-item-0"),
        "the box holds no copy of an image it refuses"
    );
}

// An agent's reply may carry no `messageId`, and neither does a person's message: the next send
// must still be its own row, with the files it carried, rather than joining the reply.
#[gpui::test]
fn a_person_message_after_an_agent_reply_stays_its_own_row(cx: &mut TestAppContext) {
    let notes = Attachment::File {
        name: "notes.md".into(),
        uri: "/tmp/notes.md".into(),
        mime_type: Some("text/markdown".into()),
        size: 6,
    };
    let (_kagan, window, _data) = show_chat_with(
        cx,
        vec![
            EventKind::Message {
                role: Role::Agent,
                text: "I can see the files.".into(),
                message_id: None,
                attachments: Vec::new(),
            },
            EventKind::Message {
                role: Role::User,
                text: "here is the note".into(),
                message_id: None,
                attachments: vec![notes],
            },
        ],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-message-2"));
    assert!(shows(cx, window, "chat-message-words-1"), "the reply");
    assert!(
        shows(cx, window, "chat-message-words-2"),
        "the person's message is its own row, not the reply's words"
    );
    assert!(
        shows(cx, window, "chat-message-attachment-0-notes.md"),
        "its file is drawn on its own row"
    );
}

#[gpui::test]
fn a_sent_cards_start_on_its_words_own_spine(cx: &mut TestAppContext) {
    let file = Attachment::File {
        name: "notes.md".into(),
        uri: "/tmp/notes.md".into(),
        mime_type: Some("text/markdown".into()),
        size: 6,
    };
    let (_kagan, window, _data) = show_chat_with(
        cx,
        vec![EventKind::Message {
            role: Role::User,
            text: "look at this".into(),
            message_id: None,
            attachments: vec![file],
        }],
    );
    wait_until(cx, |cx| {
        shows(cx, window, "chat-message-attachment-0-notes.md")
            && shows(cx, window, "chat-message-words-1")
    });
    let card = bounds_of(cx, window, "chat-message-attachment-0-notes.md")
        .origin
        .x;
    let words = bounds_of(cx, window, "chat-message-words-1").origin.x;
    assert_eq!(
        card, words,
        "a card starts on its message's own words, not at the bubble's other edge"
    );
}

#[gpui::test]
fn a_sent_message_draws_its_image_and_file(cx: &mut TestAppContext) {
    let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
    let file = Attachment::File {
        name: "notes.md".into(),
        uri: "/tmp/notes.md".into(),
        mime_type: Some("text/markdown".into()),
        size: 6,
    };
    let (_kagan, window, _data) = show_chat_with(
        cx,
        vec![EventKind::Message {
            role: Role::User,
            text: "look".into(),
            message_id: None,
            attachments: vec![
                Attachment::Image {
                    name: "shot.png".into(),
                    mime_type: "image/png".into(),
                    data: png.into(),
                    uri: Some("/tmp/shot.png".into()),
                },
                file,
            ],
        }],
    );
    wait_until(cx, |cx| {
        shows(cx, window, "chat-message-attachment-0-shot.png")
    });
    assert!(shows(cx, window, "chat-message-attachment-1-notes.md"));
}

#[gpui::test]
fn a_videos_play_mark_sits_at_the_tile_centre_clear_of_its_remove_control(cx: &mut TestAppContext) {
    let (_kagan, window, data) = show_chat_with(cx, Vec::new());
    let file = data.path().join("clip.mp4");
    std::fs::write(&file, b"fake video").unwrap();
    click(cx, window, "chat-attach");
    click(cx, window, "chat-attach-files");
    cx.simulate_path_prompt_response(move |_| Some(vec![file.clone()]));
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "chat-attach-item-0"));
    let check = |cx: &mut TestAppContext, density: &str| {
        let tile = bounds_of(cx, window, "chat-attach-item-0");
        let play = bounds_of(cx, window, "chat-attach-item-0-play");
        let remove = bounds_of(cx, window, "chat-attach-remove-0");
        let name = bounds_of(cx, window, "chat-attach-item-0-name");
        assert!(
            tile.size.height.as_f32() > 40.,
            "{density}: a video fills the thumbnail tile, not the short file card"
        );
        assert!(
            (play.center().x - tile.center().x).as_f32().abs() < 1.5,
            "{density}: the mark sits at the tile's centre"
        );
        assert!(
            play.origin.x + play.size.width <= remove.origin.x + gpui::px(0.5),
            "{density}: the mark keeps clear of the remove control"
        );
        assert!(
            name.origin.x >= tile.origin.x
                && name.origin.x + name.size.width
                    <= tile.origin.x + tile.size.width + gpui::px(0.5)
                && name.origin.y + name.size.height
                    <= tile.origin.y + tile.size.height + gpui::px(0.5),
            "{density}: the name strip lies inside the tile"
        );
        assert!(
            play.origin.y + play.size.height <= name.origin.y + gpui::px(0.5),
            "{density}: the mark keeps clear of the name and size"
        );
    };
    check(cx, "default");
    cx.update(|cx| {
        crate::theme::set_look_for_test(
            kg_domain::Look {
                row: 21,
                control: 18,
                space: kg_domain::Space {
                    xs: 3,
                    sm: 6,
                    md: 9,
                    lg: 12,
                    xl: 18,
                    xxl: 24,
                },
                ..Default::default()
            },
            cx,
        );
    });
    cx.run_until_parked();
    check(cx, "compact");
}

#[gpui::test]
fn a_waiting_message_keeps_its_files_and_an_edit_keeps_them(cx: &mut TestAppContext) {
    let (_kagan, window, data, id) = answering_chat(cx);
    let file = data.path().join("queued.txt");
    std::fs::write(&file, "one\n").unwrap();
    click(cx, window, "chat-attach");
    click(cx, window, "chat-attach-files");
    cx.simulate_path_prompt_response(move |_| Some(vec![file.clone()]));
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "chat-attach-item-0"));
    click(cx, window, "chat-send");
    wait_until(cx, |cx| shows(cx, window, "chat-queue-1"));
    assert_eq!(
        value_of(cx, window, "chat-queue-1").as_deref(),
        Some("queued.txt")
    );
    click(cx, window, "chat-queue-edit-1");
    click(cx, window, "chat-queue-save");
    wait_until(cx, |cx| shows(cx, window, "chat-queue-1"));
    let store = kg_store::Store::open(data.path().join("kagan.sqlite3")).unwrap();
    let (_, row) = store
        .queued_messages()
        .unwrap()
        .into_iter()
        .find(|(thread, _)| *thread == id)
        .expect("the waiting message");
    assert_eq!(row.attachments.len(), 1);
    assert_eq!(row.attachments[0].name(), "queued.txt");
}

#[gpui::test]
fn attaching_from_a_terminal_thread_is_refused(cx: &mut TestAppContext) {
    let (_kagan, window, data) = show_chat_with(cx, Vec::new());
    let file = data.path().join("note.txt");
    std::fs::write(&file, "hello\n").unwrap();
    let shell = run_shell(cx);
    click(cx, window, &format!("thread-{}", shell.0));
    cx.run_until_parked();
    let refused = cx
        .update_window(window, |_, window, cx| {
            crate::kagan::chat::attach_file(file, window, cx)
        })
        .unwrap();
    assert!(
        matches!(refused, Err(kg_domain::OpError::NotFound(_))),
        "a terminal screen has no chat, so the attach is not-found: {refused:?}"
    );
}

#[gpui::test]
fn attaching_from_a_window_without_a_chat_is_refused(cx: &mut TestAppContext) {
    let (_kagan, window, data) = show_chat_with(cx, Vec::new());
    let file = data.path().join("note.txt");
    std::fs::write(&file, "hello\n").unwrap();
    let show = cx.update(crate::about::show);
    cx.foreground_executor().block_test(show).unwrap();
    cx.run_until_parked();
    let about = cx
        .update(|cx| crate::kagan::kagan_windows(cx))
        .into_iter()
        .find(|handle| *handle != window)
        .expect("the About window is open");
    let refused = cx
        .update_window(about, |_, window, cx| {
            crate::kagan::chat::attach_file(file, window, cx)
        })
        .unwrap();
    assert!(
        matches!(refused, Err(kg_domain::OpError::NotFound(_))),
        "a window with no chat refuses the attach: {refused:?}"
    );
    assert!(!shows(cx, window, "chat-attach-item-0"));
}

#[gpui::test]
fn attaching_from_the_main_window_adds_the_file(cx: &mut TestAppContext) {
    let (_kagan, window, data) = show_chat_with(cx, Vec::new());
    let file = data.path().join("note.txt");
    std::fs::write(&file, "hello\n").unwrap();
    let attached = cx
        .update_window(window, |_, window, cx| {
            crate::kagan::chat::attach_file(file, window, cx)
        })
        .unwrap();
    assert!(attached.is_ok(), "the main window attaches: {attached:?}");
    wait_until(cx, |cx| shows(cx, window, "chat-attach-item-0"));
}

#[gpui::test]
fn clicking_a_sent_file_opens_it_in_the_preview(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let file = data.path().join("notes.md");
    std::fs::write(&file, "# Notes\n").unwrap();
    let id = seed_thread(
        data.path(),
        vec![EventKind::Message {
            role: Role::User,
            text: "read this".into(),
            message_id: None,
            attachments: vec![Attachment::File {
                name: "notes.md".into(),
                uri: file.display().to_string(),
                mime_type: Some("text/markdown".into()),
                size: 8,
            }],
        }],
    );
    reveal(cx, window, &id);
    wait_until(cx, |cx| {
        shows(cx, window, "chat-message-attachment-0-notes.md")
    });
    assert_eq!(
        hint_of(cx, window, "chat-message-attachment-0-notes.md").as_deref(),
        Some("Opens in Preview"),
        "a card that opens on click says so"
    );
    click(cx, window, "chat-message-attachment-0-notes.md");
    wait_until(cx, |cx| shows(cx, window, "right-tab-preview"));
    wait_until(cx, |cx| shows(cx, window, "preview-markdown-rows"));
}

#[gpui::test]
fn dropping_a_file_attaches_it(cx: &mut TestAppContext) {
    let (_kagan, window, data) = show_chat_with(cx, Vec::new());
    let file = data.path().join("dropped.md");
    std::fs::write(&file, "# notes\n").unwrap();
    let position = bounds_of(cx, window, "chat-box").center();
    cx.update_window(window, |_, window, cx| {
        window.dispatch_event(
            FileDropEvent::Entered {
                position,
                paths: ExternalPaths(vec![file.clone()].into()),
            }
            .to_platform_input(),
            cx,
        );
        window.dispatch_event(FileDropEvent::Submit { position }.to_platform_input(), cx);
    })
    .unwrap();
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "chat-attach-item-0"));
}

#[gpui::test]
fn pasting_an_image_attaches_it(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat_with(cx, Vec::new());
    let png = [
        0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, b'I', b'H', b'D',
        b'R', 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f,
        0x15, 0xc4, 0x89, 0x00, 0x00, 0x00, 0x0d, b'I', b'D', b'A', b'T', 0x78, 0x9c, 0x63, 0xfc,
        0xcf, 0xc0, 0x50, 0x0f, 0x00, 0x04, 0x85, 0x01, 0x80, 0x84, 0xa9, 0x8c, 0x21, 0x00, 0x00,
        0x00, 0x00, b'I', b'E', b'N', b'D', 0xae, 0x42, 0x60, 0x82,
    ];
    let image = Image::from_bytes(ImageFormat::Png, png.to_vec());
    cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_image(&image)));
    click(cx, window, "chat-prompt");
    press_key(cx, window, "secondary-v");
    wait_until(cx, |cx| shows(cx, window, "chat-attach-item-0"));
}

// A refusal belongs to the files that caused it, so taking one back out clears it.
#[gpui::test]
fn removing_a_file_clears_the_refusal(cx: &mut TestAppContext) {
    let (_kagan, window, data) = show_chat_with(cx, Vec::new());
    let files: Vec<_> = (0..11)
        .map(|index| {
            let path = data.path().join(format!("{index}.txt"));
            std::fs::write(&path, "x\n").unwrap();
            path
        })
        .collect();
    click(cx, window, "chat-attach");
    click(cx, window, "chat-attach-files");
    cx.simulate_path_prompt_response(move |_| Some(files.clone()));
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "chat-note"));
    click(cx, window, "chat-attach-remove-0");
    wait_until(cx, |cx| !shows(cx, window, "chat-note"));
}

#[gpui::test]
fn saving_an_empty_waiting_message_says_it_needs_text_or_a_file(cx: &mut TestAppContext) {
    let (kagan, window, _data, id) = answering_chat(cx);
    let chat = cx
        .update(|cx| kagan.read(cx).chat_view())
        .expect("the chat on screen");
    cx.update_window(window, |_, window, cx| {
        chat.update(cx, |chat, cx| chat.set_draft("two".into(), window, cx));
    })
    .unwrap();
    wait_until(cx, |cx| disabled(cx, window, "chat-send") == Some(false));
    click(cx, window, "chat-send");
    wait_until(cx, |cx| shows(cx, window, "chat-queue-1"));
    click(cx, window, "chat-queue-edit-1");
    wait_until(cx, |cx| shows(cx, window, "chat-queue-edit"));
    for _ in 0..3 {
        cx.simulate_keystrokes(window, "backspace");
    }
    click(cx, window, "chat-queue-save");
    wait_until(cx, |cx| {
        value_of(cx, window, "chat-note")
            .is_some_and(|text| text == "A message needs text or a file.")
    });
    assert_eq!(
        waiting(&id, cx),
        ["two"],
        "a save with no text keeps the message as it was"
    );
    cx.simulate_keystrokes(window, "fixed");
    assert!(
        !shows(cx, window, "chat-note"),
        "the first keystroke cleared the note"
    );
    click(cx, window, "chat-queue-save");
    wait_until(cx, |cx| waiting(&id, cx) == ["fixed"]);
    wait_until(cx, |cx| value_of(cx, window, "chat-note").is_none());
    click(cx, window, "chat-queue-edit-1");
    wait_until(cx, |cx| shows(cx, window, "chat-queue-edit"));
    for _ in 0..5 {
        cx.simulate_keystrokes(window, "backspace");
    }
    click(cx, window, "chat-queue-save");
    wait_until(cx, |cx| {
        value_of(cx, window, "chat-note")
            .is_some_and(|text| text == "A message needs text or a file.")
    });
    click(cx, window, "chat-queue-cancel");
    wait_until(cx, |cx| !shows(cx, window, "chat-queue-edit"));
    click(cx, window, "chat-queue-delete-1");
    wait_until(cx, |cx| waiting(&id, cx).is_empty());
    wait_until(cx, |cx| value_of(cx, window, "chat-note").is_none());
}

// Editing a waiting message is a field, not a second commit: the composer's Send is the one
// action fill on screen while the editor is open, and the editor's Save is outlined.
#[gpui::test]
fn editing_a_waiting_message_keeps_send_the_one_action(cx: &mut TestAppContext) {
    use gpui_kit::component::ActiveTheme as _;
    let (kagan, window, _data, _id) = answering_chat(cx);
    let chat = cx
        .update(|cx| kagan.read(cx).chat_view())
        .expect("the chat on screen");
    for text in ["two", "three"] {
        cx.update_window(window, |_, window, cx| {
            chat.update(cx, |chat, cx| chat.set_draft(text.into(), window, cx));
        })
        .unwrap();
        wait_until(cx, |cx| disabled(cx, window, "chat-send") == Some(false));
        click(cx, window, "chat-send");
    }
    wait_until(cx, |cx| shows(cx, window, "chat-queue-2"));
    // A draft again, so the composer's Send is filled while the editor is open.
    cx.update_window(window, |_, window, cx| {
        chat.update(cx, |chat, cx| chat.set_draft("four".into(), window, cx));
    })
    .unwrap();
    click(cx, window, "chat-queue-edit-1");
    wait_until(cx, |cx| shows(cx, window, "chat-queue-edit"));
    let (action, line) = cx.update(|cx| (cx.theme().button_primary, cx.theme().border));
    assert!(
        filled_with(cx, window, "chat-send", action),
        "Send keeps the action fill"
    );
    assert!(
        !filled_with(cx, window, "chat-queue-save", action),
        "the editor's Save is not a second action"
    );
    assert!(
        ringed_with(cx, window, "chat-queue-edit", line),
        "the editor's box is a field in the line token"
    );
    // One control can paint its fill as several quads; the distinct rectangles are the controls.
    let mut fills: Vec<[u32; 4]> = painted(cx, window)
        .into_iter()
        .filter(|quad| quad.background == action.into())
        .map(|quad| {
            [
                quad.bounds.origin.x.as_f32().to_bits(),
                quad.bounds.origin.y.as_f32().to_bits(),
                quad.bounds.size.width.as_f32().to_bits(),
                quad.bounds.size.height.as_f32().to_bits(),
            ]
        })
        .collect();
    fills.sort_unstable();
    fills.dedup();
    assert_eq!(
        fills.len(),
        1,
        "the chat draws exactly one action fill while a waiting message is edited"
    );
}

#[gpui::test]
fn the_attachment_row_keeps_a_gap_above_the_bar(cx: &mut TestAppContext) {
    let (_kagan, window, data) = show_chat_with(cx, Vec::new());
    let file = data.path().join("note.txt");
    std::fs::write(&file, "hello\n").unwrap();
    click(cx, window, "chat-attach");
    click(cx, window, "chat-attach-files");
    cx.simulate_path_prompt_response(move |_| Some(vec![file.clone()]));
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "chat-attach-item-0"));
    let card = bounds_of(cx, window, "chat-attach-item-0");
    let bar = bounds_of(cx, window, "chat-attach");
    let gap = bar.origin.y.as_f32() - (card.origin.y + card.size.height).as_f32();
    assert!(
        gap >= 7.5,
        "the cards keep one 8-point step above the bar, got {gap}"
    );
}

#[gpui::test]
fn the_eleventh_file_is_refused_by_count(cx: &mut TestAppContext) {
    let (_kagan, window, data) = show_chat_with(cx, Vec::new());
    let files: Vec<_> = (0..11)
        .map(|index| {
            let path = data.path().join(format!("{index}.txt"));
            std::fs::write(&path, "x\n").unwrap();
            path
        })
        .collect();
    click(cx, window, "chat-attach");
    click(cx, window, "chat-attach-files");
    cx.simulate_path_prompt_response(move |_| Some(files.clone()));
    cx.run_until_parked();
    let notice = value_of(cx, window, "chat-note").unwrap_or_default();
    assert!(notice.contains("up to 10 files"), "{notice}");
    assert!(shows(cx, window, "chat-attach-item-9"));
    assert!(!shows(cx, window, "chat-attach-item-10"));
}

#[gpui::test]
fn the_plus_menu_attaches_a_file_and_the_x_removes_it(cx: &mut TestAppContext) {
    let (_kagan, window, data) = show_chat_with(cx, Vec::new());
    let file = data.path().join("note.txt");
    std::fs::write(&file, "hello\n").unwrap();
    click(cx, window, "chat-attach");
    click(cx, window, "chat-attach-files");
    assert!(cx.did_prompt_for_paths());
    cx.simulate_path_prompt_response(move |_| Some(vec![file.clone()]));
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "chat-attach-item-0"));
    assert_eq!(
        value_of(cx, window, "chat-attach-item-0"),
        Some("note.txt, 6 B".to_owned())
    );
    click(cx, window, "chat-attach-remove-0");
    wait_until(cx, |cx| !shows(cx, window, "chat-attach-item-0"));
}

// A wrapped card row makes the box tall; the menu still opens on its own button, right above it,
// rather than at the top of the composer.
#[gpui::test]
fn the_plus_menu_opens_on_its_button_with_a_wrapped_row(cx: &mut TestAppContext) {
    let (_kagan, window, data) = show_chat_with(cx, Vec::new());
    show_panels(cx, window);
    let files: Vec<_> = (1..=5)
        .map(|n| {
            let file = data.path().join(format!("{n}.txt"));
            std::fs::write(&file, "one\n").unwrap();
            file
        })
        .collect();
    for (index, file) in files.into_iter().enumerate() {
        click(cx, window, "chat-attach");
        click(cx, window, "chat-attach-files");
        cx.simulate_path_prompt_response(move |_| Some(vec![file.clone()]));
        cx.run_until_parked();
        wait_until(cx, |cx| {
            shows(cx, window, &format!("chat-attach-item-{index}"))
        });
    }
    let row = bounds_of(cx, window, "chat-attachments");
    assert!(
        row.size.height > row.size.width / 10.,
        "the cards wrap: {row:?}"
    );
    click(cx, window, "chat-attach");
    wait_until(cx, |cx| shows(cx, window, "chat-attach-files"));
    let item = bounds_of(cx, window, "chat-attach-files");
    let plus = bounds_of(cx, window, "chat-attach");
    assert!(
        item.origin.x >= plus.origin.x,
        "the menu starts at the button's own edge: {item:?} against {plus:?}"
    );
    let gap = plus.origin.y - item.bottom();
    assert!(
        (0.0..=60.0).contains(&gap.as_f32()),
        "the menu sits on its button, not at the box's top: {gap:?}"
    );
}

#[gpui::test]
fn two_attachments_of_one_name_are_two_cards(cx: &mut TestAppContext) {
    let one = Attachment::File {
        name: "same.txt".into(),
        uri: "/tmp/one/same.txt".into(),
        mime_type: Some("text/plain".into()),
        size: 4,
    };
    let two = Attachment::File {
        name: "same.txt".into(),
        uri: "/tmp/two/same.txt".into(),
        mime_type: Some("text/plain".into()),
        size: 4,
    };
    let (_kagan, window, _data) = show_chat_with(
        cx,
        vec![EventKind::Message {
            role: Role::User,
            text: "two files with the same name".into(),
            message_id: None,
            attachments: vec![one, two],
        }],
    );
    wait_until(cx, |cx| {
        shows(cx, window, "chat-message-attachment-0-same.txt")
            && shows(cx, window, "chat-message-attachment-1-same.txt")
    });
    assert_eq!(
        label(cx, window, "chat-message-attachment-0-same.txt"),
        "same.txt, 4 B, 1 of 2"
    );
    assert_eq!(
        label(cx, window, "chat-message-attachment-1-same.txt"),
        "same.txt, 4 B, 2 of 2"
    );
}

// A person's message is one event of its own: a turn that wrote no agent message between two
// sends must not join them, or the second message shows the first message's words and its files.
#[gpui::test]
fn two_sent_messages_stay_two_rows(cx: &mut TestAppContext) {
    let notes = Attachment::File {
        name: "notes.md".into(),
        uri: "/tmp/notes.md".into(),
        mime_type: Some("text/markdown".into()),
        size: 6,
    };
    let second = Attachment::File {
        name: "second.txt".into(),
        uri: "/tmp/second.txt".into(),
        mime_type: Some("text/plain".into()),
        size: 2,
    };
    let (_kagan, window, _data) = show_chat_with(
        cx,
        vec![
            EventKind::Message {
                role: Role::User,
                text: "here are the two files".into(),
                message_id: None,
                attachments: vec![notes],
            },
            EventKind::Message {
                role: Role::User,
                text: String::new(),
                message_id: None,
                attachments: vec![second],
            },
        ],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-message-2"));
    assert!(shows(cx, window, "chat-message-words-1"));
    assert!(
        shows(cx, window, "chat-message-attachment-0-notes.md"),
        "the first message keeps its own card"
    );
    assert!(
        shows(cx, window, "chat-message-attachment-0-second.txt"),
        "the second message draws its own card in its own row"
    );
}

// The sheet's scrim takes the click: it closes the sheet and the chip under it does not run.
#[gpui::test]
fn a_click_under_the_sheet_closes_it_without_opening_the_card(cx: &mut TestAppContext) {
    let (_kagan, window, _data) =
        show_running_chat(cx, vec![described_model("opus", SEARCHABLE_MODELS)]);
    wait_until(cx, |cx| shows(cx, window, "chat-model-chip"));
    cx.simulate_keystrokes(window, &chord("ShortcutSheet"));
    cx.run_until_parked();
    assert!(shows(cx, window, "shortcut-sheet"));
    // The composer's context row sits under the box, so in this window the model chip ends up
    // under the sheet's card: the scrim is reached beside the card instead of through the chip.
    let sheet = bounds_of(cx, window, "shortcut-sheet");
    let beside = point(sheet.right() + px(50.), sheet.center().y);
    cx.update_window(window, |_, window, cx| {
        crate::ui_dispatch::click_at(window, beside, cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert!(
        !shows(cx, window, "shortcut-sheet"),
        "the click left the sheet open"
    );
    assert!(
        !shows(cx, window, "chat-option-row-model-opus"),
        "the scrim let the click through"
    );
    click(cx, window, "chat-model-chip");
    assert!(
        shows(cx, window, "chat-option-row-model-opus"),
        "a second click opens the model card"
    );
}

// The composer and the card that takes its place own the center's bottom, so the toast's corner
// never crosses them.
#[gpui::test]
fn a_toast_stays_off_the_composer_and_the_approval_card(cx: &mut TestAppContext) {
    let (window, _data) = show_approval(cx, ToolKind::Execute, permission_options(), None);
    wait_until(cx, |cx| shows(cx, window, "chat-approval-pn_1"));
    cx.update_window(window, |_, window, cx| window.focus_next(cx))
        .unwrap();
    cx.run_until_parked();
    wait_until(cx, |cx| focused_name(cx, window).is_some());
    cx.dispatch_action(window, crate::kagan::SaveDiagnostics);
    wait_until(cx, |cx| shows(cx, window, "toast"));
    let toast = bounds_of(cx, window, "toast");
    assert!(
        !toast.intersects(&bounds_of(cx, window, "chat-column")),
        "the toast is over the composer's column"
    );
    assert!(
        !toast.intersects(&bounds_of(cx, window, "chat-approval-pn_1")),
        "the toast is over the question card"
    );
}

#[gpui::test]
fn a_toast_stays_off_a_question_docked_in_the_composer(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat(cx);
    let id = ThreadId("thr_chat".into());
    cx.dispatch_action(window, crate::kagan::SaveDiagnostics);
    wait_until(cx, |cx| shows(cx, window, "toast"));
    let _ask = cx.update(|cx| {
        Workspace::dispatch(
            Op::Thread(ThreadOp::Ask {
                id: id.clone(),
                title: "Ship it?".into(),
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
    wait_until(cx, |cx| !pending(cx, &id).is_empty());
    let question = pending(cx, &id).into_iter().next().expect("question");
    let card = format!("ask-card-{}", question.id.0);
    wait_until(cx, |cx| shows(cx, window, &card));
    assert!(
        !bounds_of(cx, window, "toast").intersects(&bounds_of(cx, window, &card)),
        "the toast is over the question card"
    );
}

// The prompt the person saw: long prose, headings, lists, inline code, a URL, a table and a
// fenced block, so every block a message can carry is measured at once.
const LONG_MESSAGE: &str = "You are one of 4 parallel agents improving the Subtobia webapp (React 19 + Vite + react-router 7 + Tailwind 4 + shadcn/Radix) and this line is deliberately long enough to pass the bubble edge by a wide margin because it never breaks anywhere https://developer.chrome.com/docs/performance/very-long-path-that-never-breaks-anywhere?with=params

## Goal (shared by all 4 agents)
Make the UI and UX clean, simple, and as intuitive as possible. Apply Chrome's Modern Web Guidance (https://developer.chrome.com/docs/modern-web-guidance).

## Modern Web Guidance: how to use it
The CLI works without install. Run it from /tmp so it does not touch the repo:

- cd /tmp && npx -y modern-web-guidance@latest search \"<what you are doing>\" finds guides.
- cd /tmp && npx -y modern-web-guidance@latest legacy-scan <this worktree path> lists legacy patterns. Check a guide before changing.

## Rules
1. Follow the existing design system. Use components in `components/ui/*` and the tokens in `styles/theme.css` (bg-background, text-foreground, and so on).
2. Do not add dependencies. Removing unused ones is good (only the cleanup owner edits `package.json`).
3. Do not change contract logic, fee math, transaction building, or anything in `app/contracts/**`, `security/**`, `api/**`, `viewport-and-max-width`.
4. Keep every `data-testid` that exists today. The e2e tests in `e2e-tests/` depend on them.

| File | Check |
| --- | --- |
| `components/ui/button.tsx` | every variant |
| `styles/theme.css` | the tokens |

```
cargo test --workspace --locked --all-targets --no-fail-fast -- --nocapture some_very_long_test_filter_name_that_cannot_wrap
```
";

// The longest line of a message must end inside its own box: the bubble for a person, and the
// transcript's column for the agent. A line sized by its own text would paint past both.
#[gpui::test]
fn a_long_message_wraps_inside_its_box(cx: &mut TestAppContext) {
    let said = |role: Role, text: &str| EventKind::Message {
        role,
        text: text.into(),
        message_id: None,
        attachments: Vec::new(),
    };
    let (window, _data) = chat_window(
        cx,
        vec![
            said(Role::User, LONG_MESSAGE),
            said(Role::Agent, LONG_MESSAGE),
        ],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-message-words-1"));
    let column = bounds_of(cx, window, "chat-message-1");
    let bubble = bounds_of(cx, window, "chat-message-bubble-1");
    let words = bounds_of(cx, window, "chat-message-words-1");
    let right =
        |bounds: gpui::Bounds<gpui::Pixels>| bounds.origin.x.as_f32() + bounds.size.width.as_f32();
    let column_right = right(column);
    assert!(
        bubble.size.width.as_f32() <= column.size.width.as_f32() * 0.8 + 0.5,
        "the person's bubble keeps the column's 80%: {} of {}",
        bubble.size.width.as_f32(),
        column.size.width.as_f32()
    );
    assert!(
        right(words) <= right(bubble) + 0.5,
        "the longest line ends past the bubble: {} of {}",
        right(words),
        right(bubble)
    );
    let reply = bounds_of(cx, window, "chat-message-2");
    let reply_words = bounds_of(cx, window, "chat-message-words-2");
    assert!(
        right(reply_words) <= right(reply) + 0.5 && right(reply) <= column_right + 0.5,
        "the agent's longest line ends past its column: {} of {}",
        right(reply_words),
        right(reply)
    );
}

// A person's own words keep the line breaks they typed: a message of three lines draws three
// lines, not one paragraph with the breaks turned into spaces.
#[gpui::test]
fn a_persons_message_keeps_the_line_breaks_they_typed(cx: &mut TestAppContext) {
    let said = |text: &str| EventKind::Message {
        role: Role::User,
        text: text.into(),
        message_id: None,
        attachments: Vec::new(),
    };
    let (window, _data) = chat_window(
        cx,
        vec![
            said("Line one.\nLine two is short.\nLast line."),
            said("Line one. Line two is short. Last line."),
        ],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-message-words-1"));
    let typed = bounds_of(cx, window, "chat-message-words-1")
        .size
        .height
        .as_f32();
    let unwrapped = bounds_of(cx, window, "chat-message-words-2")
        .size
        .height
        .as_f32();
    assert!(
        typed >= unwrapped * 2.5,
        "three typed lines take three lines: {typed} against {unwrapped}"
    );
}

// A short message keeps its own width rather than filling the bubble's 80%.
#[gpui::test]
fn a_short_message_keeps_its_own_width(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat(cx);
    wait_until(cx, |cx| shows(cx, window, "chat-message-bubble-1"));
    let column = bounds_of(cx, window, "chat-message-1");
    let bubble = bounds_of(cx, window, "chat-message-bubble-1");
    assert!(
        bubble.size.width.as_f32() < column.size.width.as_f32() * 0.5,
        "the bubble is as wide as its words: {} of {}",
        bubble.size.width.as_f32(),
        column.size.width.as_f32()
    );
}

// The keyboard alone reaches a message: from the box, Shift+Tab walks the transcript's rows.
fn focus_message(cx: &mut TestAppContext, window: AnyWindowHandle, row: u64) {
    click(cx, window, "chat-prompt");
    let id = format!("chat-message-{row}");
    for _ in 0..40 {
        cx.simulate_keystrokes(window, "shift-tab");
        cx.run_until_parked();
        if focused_of(cx, window, &id) == Some(true) {
            return;
        }
    }
    panic!("the keyboard never reached {id} from the box");
}

// The prose keeps a 640 measure inside the 760 column, so a line reads at about 95 characters.
#[gpui::test]
fn agent_prose_keeps_a_readable_measure_in_a_wide_transcript(cx: &mut TestAppContext) {
    let text = "The hero pins itself to the viewport, so the copy and the land compete for the \
                same space. A shorter minimum height lets the copy stay above the fold. "
        .repeat(3);
    let (window, _data) = chat_window(
        cx,
        vec![EventKind::Message {
            role: Role::Agent,
            text,
            message_id: None,
            attachments: Vec::new(),
        }],
    );
    cx.simulate_window_resize(window, gpui::size(px(1200.), px(700.)));
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "chat-message-1"));
    let message = bounds_of(cx, window, "chat-message-1");
    let words = bounds_of(cx, window, "chat-message-words-1");
    assert_eq!(
        message.size.width.as_f32(),
        760.,
        "the transcript column is whole"
    );
    assert_eq!(
        words.size.width.as_f32(),
        640.,
        "the prose keeps its measure inside the column"
    );
}

// The copy chip sits in the free margin beside the prose once the column is whole, on the last
// line, and keyboard focus shows it: the message is its own Tab stop.
#[gpui::test]
fn a_focused_message_shows_its_chip_beside_the_prose(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat_with(
        cx,
        vec![EventKind::Message {
            role: Role::Agent,
            text: "The hero pins itself to the viewport, so the copy and the land compete.".into(),
            message_id: None,
            attachments: Vec::new(),
        }],
    );
    cx.simulate_window_resize(window, gpui::size(px(1200.), px(700.)));
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "chat-message-1"));
    assert!(
        !shows(cx, window, "chat-copy-1"),
        "the chip waits for the pointer or the keyboard"
    );
    focus_message(cx, window, 1);
    wait_until(cx, |cx| shows(cx, window, "chat-copy-1"));
    let words = bounds_of(cx, window, "chat-message-words-1");
    let message = bounds_of(cx, window, "chat-message-1");
    let copy = bounds_of(cx, window, "chat-copy-1");
    assert!(
        copy.origin.x >= words.origin.x + words.size.width,
        "the chip sits in the margin right of the prose: {} of {}",
        copy.origin.x,
        words.origin.x + words.size.width
    );
    assert!(
        (copy.origin.y + copy.size.height - (message.origin.y + message.size.height))
            .abs()
            .as_f32()
            <= 2.,
        "the chip is bottom-aligned with the last line: copy {copy:?} message {message:?}"
    );
}

// The chip hides itself as soon as the message loses the keyboard, so its Copy takes no Tab stop:
// one Tab goes on to the next drawn control.
#[gpui::test]
fn tab_from_a_message_lands_on_the_next_drawn_stop(cx: &mut TestAppContext) {
    let (_kagan, window, _data) =
        show_chat_with(cx, vec![message("m1", "One."), message("m2", "Two.")]);
    wait_until(cx, |cx| shows(cx, window, "chat-message-1"));
    focus_message(cx, window, 1);
    wait_until(cx, |cx| shows(cx, window, "chat-copy-1"));
    press_key(cx, window, "tab");
    // On the code before this fix the chip's Copy took the keyboard and nothing drew it, so no
    // element reports the focused handle and `focused_name` stays on the message that contains it.
    wait_until(cx, |cx| {
        focused_name(cx, window).as_deref() == Some("chat-message-2")
    });
}

// Without a margin the chip overlays the words' end on the message's own fill, and takes no
// height: focusing it moves nothing.
#[gpui::test]
fn a_narrow_column_overlays_the_chip_and_moves_nothing(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat_with(
        cx,
        vec![EventKind::Message {
            role: Role::Agent,
            text: "The hero pins itself to the viewport, so the copy and the land compete.".into(),
            message_id: None,
            attachments: Vec::new(),
        }],
    );
    cx.simulate_window_resize(window, gpui::size(px(900.), px(700.)));
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "chat-message-1"));
    let before = bounds_of(cx, window, "chat-message-1");
    focus_message(cx, window, 1);
    wait_until(cx, |cx| shows(cx, window, "chat-copy-1"));
    let after = bounds_of(cx, window, "chat-message-1");
    let copy = bounds_of(cx, window, "chat-copy-1");
    let message = after;
    assert!(
        (message.origin.y + message.size.height - (before.origin.y + before.size.height))
            .abs()
            .as_f32()
            <= 2.,
        "the chip reserves no height"
    );
    assert!(
        (copy.origin.x + copy.size.width - (message.origin.x + message.size.width))
            .abs()
            .as_f32()
            <= 2.,
        "the chip overlays the words' own end"
    );
    assert!(
        shows(cx, window, "chat-copy-fade-1"),
        "the pill fades into the text under it"
    );
}

// A row whose title already opens with its own verb draws the title alone, and keeps the kind in
// the row's name and on its icon.
#[gpui::test]
fn a_work_row_drops_the_label_its_title_already_says(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat_with(
        cx,
        vec![tool(
            "t1",
            ToolKind::Read,
            ToolStatus::Completed,
            "Read src/app.css",
            Some(serde_json::json!({"uri": "src/app.css"})),
            Some("one line"),
        )],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-work-1"));
    let row = bounds_of(cx, window, "chat-work-1");
    let title = bounds_of(cx, window, "chat-row-title-1");
    assert_eq!(
        title.origin.x.as_f32() - row.origin.x.as_f32(),
        24.,
        "the title starts on the icon's spine, where the label would be"
    );
    assert!(
        label(cx, window, "chat-work-1").starts_with("Read file Read src/app.css"),
        "the row still says its kind to a reader: {}",
        label(cx, window, "chat-work-1")
    );
}

// An edit names the file from the thread's folder, not the whole path the agent sent.
#[gpui::test]
fn an_edit_names_the_file_from_the_threads_folder(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let path = data.path().join("src/app.css").display().to_string();
    let id = seed_thread(
        data.path(),
        vec![tool(
            "t1",
            ToolKind::Edit,
            ToolStatus::Completed,
            "Edited file",
            Some(serde_json::json!({ "file_path": path })),
            None,
        )],
    );
    reveal(cx, window, &id);
    wait_until(cx, |cx| shows(cx, window, "chat-work-1"));
    let name = label(cx, window, "chat-work-1");
    assert!(
        name.starts_with("Edited file src/app.css"),
        "the row names the file from the folder: {name}"
    );
    assert!(
        !name.contains(data.path().to_str().unwrap_or_default()),
        "the row never prints the whole path: {name}"
    );
}

// The diff in chat draws a file header of its own and drops the patch's raw --- and +++ lines.
#[gpui::test]
fn a_shared_diff_draws_one_file_header_and_no_raw_patch_header(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let path = data.path().join("src/app.css").display().to_string();
    let id = seed_thread(
        data.path(),
        vec![EventKind::Tool(ToolCall {
            id: "t1".into(),
            name: None,
            kind: Some(ToolKind::Edit),
            title: Some("Edited file".into()),
            status: Some(ToolStatus::Completed),
            input: Some(serde_json::json!({ "file_path": path })),
            output: None,
            diff: vec![kg_domain::ToolDiff {
                path,
                old: Some("one\ntwo\n".into()),
                new: "one\nthree\n".into(),
            }],
            locations: Vec::new(),
            approval: None,
        })],
    );
    reveal(cx, window, &id);
    wait_until(cx, |cx| shows(cx, window, "chat-work-1"));
    click(cx, window, "chat-work-1");
    wait_until(cx, |cx| shows(cx, window, "chat-diff-head-1-0"));
    assert!(
        shows(cx, window, "chat-diff-copy-1-0"),
        "the header carries the path's own Copy"
    );
    let header = bounds_of(cx, window, "chat-diff-head-1-0");
    assert_eq!(
        header.size.height.as_f32(),
        28.,
        "the file header takes a row's height"
    );
    let folder = bounds_of(cx, window, "chat-diff-folder-1-0");
    let name = bounds_of(cx, window, "chat-diff-name-1-0");
    assert!(
        (folder.origin.x.as_f32() + folder.size.width.as_f32() - name.origin.x.as_f32()).abs()
            <= 0.5,
        "the path is one run, with no gap between its parts: {folder:?} {name:?}"
    );
    assert_eq!(
        label(cx, window, "chat-diff-head-1-0"),
        "src/app.css",
        "the header says one path"
    );
    assert!(
        shows(cx, window, "chat-link-review-1"),
        "the step to the review sits under the patch"
    );
    let link = bounds_of(cx, window, "chat-link-review-1");
    let body = bounds_of(cx, window, "chat-work-body-1");
    assert!(
        link.size.width.as_f32() < body.size.width.as_f32() / 2.,
        "the link sizes to its words: {} of {}",
        link.size.width.as_f32(),
        body.size.width.as_f32()
    );
}

// A message whose last block is a fence takes the whole column, so the chip has no margin and
// overlays the block's end on a pill with a fade. Both fence markers draw one.
#[gpui::test]
fn a_message_that_ends_in_a_block_overlays_its_chip(cx: &mut TestAppContext) {
    let said = |id: &str, text: &str| EventKind::Message {
        role: Role::Agent,
        text: text.into(),
        message_id: Some(id.into()),
        attachments: Vec::new(),
    };
    let said_ =
        "The change lands in one file.\n\n```sh\nkg plugin install ./examples/plugins/chat\n```\n";
    let said_tilde =
        "The change lands in one file.\n\n~~~sh\nkg plugin install ./examples/plugins/chat\n~~~\n";
    let (_kagan, window, _data) =
        show_chat_with(cx, vec![said("m1", said_), said("m2", said_tilde)]);
    cx.simulate_window_resize(window, gpui::size(px(1200.), px(700.)));
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "chat-message-2"));
    for row in [2, 1] {
        focus_message(cx, window, row);
        let copy = format!("chat-copy-{row}");
        let fade = format!("chat-copy-fade-{row}");
        wait_until(cx, |cx| shows(cx, window, &copy));
        assert!(
            shows(cx, window, &fade),
            "row {row}: a block fills the margin, so the chip takes a pill and a fade"
        );
    }
    let copy = bounds_of(cx, window, "chat-copy-1");
    let message = bounds_of(cx, window, "chat-message-1");
    assert!(
        copy.origin.x + copy.size.width <= message.origin.x + message.size.width + gpui::px(0.5),
        "the chip overlays the block's own end, inside the row"
    );
}

fn codeblock_copies(cx: &mut TestAppContext, window: AnyWindowHandle) -> Vec<String> {
    cx.update_window(window, |_, window, _| {
        let mut ids: Vec<String> = crate::ui_registry::snapshots(window)
            .into_iter()
            .filter_map(|element| {
                element.path.last().and_then(|id| match id {
                    ElementId::Name(name)
                        if name.contains("codeblock-copy-") && !name.ends_with("-button") =>
                    {
                        Some(name.to_string())
                    }
                    _ => None,
                })
            })
            .collect();
        ids.sort_by_key(|id| {
            id.rsplit('-')
                .next()
                .and_then(|n| n.parse::<usize>().ok())
                .unwrap_or(usize::MAX)
        });
        ids.dedup();
        ids
    })
    .unwrap()
}

#[gpui::test]
fn a_fenced_block_copies_only_its_code_while_the_message_copies_all(cx: &mut TestAppContext) {
    let text = "Run this:\n\n```bash\necho hi\n```\n";
    let (_kagan, window, _data) = show_chat_with(cx, vec![message("m1", text)]);
    wait_until(cx, |cx| shows(cx, window, "chat-message-1"));
    crate::tests::sidebar::layout::hover_row(cx, window, "chat-message-1");
    wait_until(cx, |cx| shows(cx, window, "chat-copy-1"));
    wait_until(cx, |cx| !codeblock_copies(cx, window).is_empty());
    let block = codeblock_copies(cx, window).remove(0);
    click(cx, window, &block);
    wait_until(cx, |cx| {
        clipboard(cx).is_some_and(|copied| copied.contains("echo hi"))
    });
    assert!(
        !clipboard(cx).is_some_and(|copied| copied.contains("Run this")),
        "the block's Copy took the prose too: {:?}",
        clipboard(cx)
    );
    assert_eq!(
        label(cx, window, &block),
        "Copied",
        "the block's Copy says what it did"
    );
    cx.executor().advance_clock(Duration::from_secs(2));
    cx.run_until_parked();
    assert_eq!(label(cx, window, &block), "Copy code");
    cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_string("before".into())));
    click(cx, window, "chat-copy-1");
    wait_until(cx, |cx| clipboard(cx).as_deref() == Some(text));
    assert!(
        !bounds_of(cx, window, &block).intersects(&bounds_of(cx, window, "chat-copy-1")),
        "the message chip sits on the block's own Copy"
    );
    let words = bounds_of(cx, window, "chat-message-words-1");
    let chip = bounds_of(cx, window, "chat-copy-1");
    assert!(
        chip.origin.y >= words.origin.y + words.size.height - px(0.5),
        "the message chip overlaps the trailing block: words={words:?} chip={chip:?}"
    );
}

#[gpui::test]
fn two_fenced_blocks_in_one_message_copy_only_their_own_code(cx: &mut TestAppContext) {
    let text = "First:\n\n```bash\necho one\n```\n\nSecond:\n\n```sh\necho two\n```\n";
    let (_kagan, window, _data) = show_chat_with(cx, vec![message("m1", text)]);
    wait_until(cx, |cx| shows(cx, window, "chat-message-1"));
    crate::tests::sidebar::layout::hover_row(cx, window, "chat-message-1");
    wait_until(cx, |cx| codeblock_copies(cx, window).len() == 2);
    let blocks = codeblock_copies(cx, window);
    assert_ne!(
        blocks[0], blocks[1],
        "each fenced block carries its own Copy: {blocks:?}"
    );
    click(cx, window, &blocks[0]);
    wait_until(cx, |cx| {
        clipboard(cx)
            .is_some_and(|copied| copied.contains("echo one") && !copied.contains("echo two"))
    });
    assert!(
        !clipboard(cx).is_some_and(|copied| copied.contains("First")),
        "the first block's Copy took the prose too: {:?}",
        clipboard(cx)
    );
    click(cx, window, &blocks[1]);
    wait_until(cx, |cx| {
        clipboard(cx)
            .is_some_and(|copied| copied.contains("echo two") && !copied.contains("echo one"))
    });
    assert!(
        !clipboard(cx).is_some_and(|copied| copied.contains("Second")),
        "the second block's Copy took the prose too: {:?}",
        clipboard(cx)
    );
}

// A person's block is inside the bubble, so the free space at the bubble's left stays free: the
// chip sits there, with no pill and no fade.
#[gpui::test]
fn a_persons_message_that_ends_in_a_block_keeps_the_chip_at_its_left(cx: &mut TestAppContext) {
    let text =
        "The change lands in one file.\n\n```sh\nkg plugin install ./examples/plugins/chat\n```\n";
    let (_kagan, window, _data) = show_chat_with(
        cx,
        vec![EventKind::Message {
            role: Role::User,
            text: text.into(),
            message_id: None,
            attachments: Vec::new(),
        }],
    );
    cx.simulate_window_resize(window, gpui::size(px(1200.), px(700.)));
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "chat-message-1"));
    focus_message(cx, window, 1);
    wait_until(cx, |cx| shows(cx, window, "chat-copy-1"));
    assert!(
        !shows(cx, window, "chat-copy-fade-1"),
        "a bubble's block leaves the space at its left free"
    );
    let copy = bounds_of(cx, window, "chat-copy-1");
    let bubble = bounds_of(cx, window, "chat-message-bubble-1");
    let gap = bubble.origin.x.as_f32() - (copy.origin.x.as_f32() + copy.size.width.as_f32());
    assert!(
        (0. ..=16.).contains(&gap),
        "the chip sits at the bubble's left, one gap clear of it: {copy:?} {bubble:?}"
    );
}

// The keyboard's ring frames the whole agent message — its prose, a wide fenced block and the
// time and Copy in the margin — and a person's frames only the bubble and the chip at its left,
// both on the design's row padding, and focusing moves nothing.
#[gpui::test]
fn the_keyboard_ring_frames_the_whole_message(cx: &mut TestAppContext) {
    let said = |role: Role, text: &str| EventKind::Message {
        role,
        text: text.into(),
        message_id: None,
        attachments: Vec::new(),
    };
    let long = "The hero pins itself to the viewport, so the copy and the land compete.";
    let block = "The step 2 command is on your clipboard:\n\n```sh\n\
~/.cache/apm-ask/~/handoffs-2026-12-16/step2-update-2442-and-15575.sh \\\n\
  https://github.com/user-attachments/assets/3a74cf4b-4254-4728-9bd7-5f3f276ae4c0\n\
```\n\nThen say \"go\" and I'll run the review on #1725 and on the latest #2442.";
    let short = "Done.";
    let (_kagan, window, _data) = show_chat_with(
        cx,
        vec![
            said(Role::User, long),
            said(Role::Agent, block),
            said(Role::User, short),
        ],
    );
    cx.simulate_window_resize(window, gpui::size(px(1200.), px(700.)));
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "chat-message-3"));
    let (ring, inset, scale) = cx
        .update_window(window, |_, window, cx| {
            (
                cx.theme().ring,
                crate::design::space(crate::design::SpaceStep::Sm, cx),
                window.scale_factor(),
            )
        })
        .unwrap();
    for row in [1, 2, 3] {
        assert_ring_frames_row(cx, window, row, ring, inset, scale);
    }
}

fn assert_ring_frames_row(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    row: u64,
    ring: gpui::Hsla,
    inset: f32,
    scale: f32,
) {
    let boxed = format!("chat-message-{row}");
    let inner = if row == 2 {
        "chat-message-words-2".to_owned()
    } else {
        format!("chat-message-bubble-{row}")
    };
    let before = bounds_of(cx, window, &boxed);
    let before_inner = bounds_of(cx, window, &inner);
    focus_message(cx, window, row);
    wait_until(cx, |cx| shows(cx, window, &format!("chat-copy-{row}")));
    let after = bounds_of(cx, window, &boxed);
    let after_inner = bounds_of(cx, window, &inner);
    for (name, before, after) in [(&boxed, before, after), (&inner, before_inner, after_inner)] {
        assert!(
            (before.origin.x.as_f32() - after.origin.x.as_f32()).abs() <= 0.5
                && (before.origin.y.as_f32() - after.origin.y.as_f32()).abs() <= 0.5
                && (before.size.width.as_f32() - after.size.width.as_f32()).abs() <= 0.5
                && (before.size.height.as_f32() - after.size.height.as_f32()).abs() <= 0.5,
            "row {row}: focusing moved {name}: {before:?} then {after:?}"
        );
    }
    let edges = |bounds: gpui::Bounds<gpui::Pixels>| {
        let (left, top) = (bounds.origin.x.as_f32(), bounds.origin.y.as_f32());
        (
            left,
            top,
            left + bounds.size.width.as_f32(),
            top + bounds.size.height.as_f32(),
        )
    };
    let (left, top, right, bottom, framed) = if row == 2 {
        let (left, top, right, bottom) = edges(after);
        (left, top, right, bottom, boxed.clone())
    } else {
        let (bx0, by0, bx1, by1) = edges(after_inner);
        let (cx0, cy0, cx1, cy1) =
            edges(bounds_of(cx, window, &format!("chat-message-chip-{row}")));
        (
            bx0.min(cx0),
            by0.min(cy0),
            bx1.max(cx1),
            by1.max(cy1),
            format!("the bubble and chip {inner}"),
        )
    };
    let painted = ringed_box(cx, window, "chat-transcript", ring).expect("the ring");
    for (painted, want, edge, out) in [
        (painted.0 / scale, left, "left", -inset),
        (painted.1 / scale, top, "top", -inset),
        (painted.2 / scale, right, "right", inset),
        (painted.3 / scale, bottom, "bottom", inset),
    ] {
        assert!(
            (painted - (want + out)).abs() <= 2.,
            "row {row}: the ring's {edge} is {painted}, not {framed}'s {want} {out} out"
        );
    }
    let copy = bounds_of(cx, window, &format!("chat-copy-{row}"));
    assert!(
        painted.0 / scale <= copy.origin.x.as_f32()
            && painted.2 / scale >= copy.origin.x.as_f32() + copy.size.width.as_f32()
            && painted.1 / scale <= copy.origin.y.as_f32()
            && painted.3 / scale >= copy.origin.y.as_f32() + copy.size.height.as_f32(),
        "row {row}: the time and Copy sit outside the ring: {copy:?} in {painted:?}"
    );
    if row == 2 {
        let words = bounds_of(cx, window, "chat-message-words-2");
        let blocks = codeblock_copies(cx, window);
        let block_copy = bounds_of(cx, window, &blocks[0]);
        assert!(
            block_copy.origin.x.as_f32() + block_copy.size.width.as_f32()
                > words.origin.x.as_f32() + words.size.width.as_f32(),
            "the wide block reaches past the prose measure: {block_copy:?} in {words:?}"
        );
        assert!(
            painted.0 / scale <= block_copy.origin.x.as_f32()
                && painted.2 / scale
                    >= block_copy.origin.x.as_f32() + block_copy.size.width.as_f32(),
            "row {row}: the code block sits outside the ring: {block_copy:?} in {painted:?}"
        );
    }
    if row == 3 {
        let column = after;
        assert!(
            after_inner.size.width.as_f32() < column.size.width.as_f32() * 0.5,
            "the short message keeps its own bubble: {after_inner:?} in {column:?}"
        );
        assert!(
            painted.2 / scale - painted.0 / scale < column.size.width.as_f32(),
            "the short person's ring spans the column instead of the bubble and chip: {painted:?} in {column:?}"
        );
    }
}

// The keyboard walks every message, not only the first: each row is its own stop, and its Copy
// shows with it. The walk is Shift+Tab from the box, because the list builds its rows newest first.
#[gpui::test]
fn tab_from_one_message_reaches_the_next(cx: &mut TestAppContext) {
    let said = |id: &str, text: &str| EventKind::Message {
        role: Role::Agent,
        text: text.into(),
        message_id: Some(id.into()),
        attachments: Vec::new(),
    };
    let (_kagan, window, _data) = show_chat_with(
        cx,
        vec![said("m1", "one"), said("m2", "two"), said("m3", "three")],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-message-3"));
    click(cx, window, "chat-prompt");
    for row in [3, 2, 1] {
        cx.simulate_keystrokes(window, "shift-tab");
        cx.run_until_parked();
        let id = format!("chat-message-{row}");
        assert_eq!(
            focused_of(cx, window, &id),
            Some(true),
            "Shift+Tab from the box reaches {id}"
        );
        wait_until(cx, |cx| shows(cx, window, &format!("chat-copy-{row}")));
    }
    assert!(
        !shows(cx, window, "chat-copy-3"),
        "only the row the keyboard is on shows its chip"
    );
}

// Enter on the message the keyboard is on copies it, so the Copy never needs the pointer.
#[gpui::test]
fn enter_on_a_focused_message_copies_it(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat_with(
        cx,
        vec![EventKind::Message {
            role: Role::Agent,
            text: "say hi".into(),
            message_id: None,
            attachments: Vec::new(),
        }],
    );
    cx.write_to_clipboard(ClipboardItem::new_string("before".into()));
    wait_until(cx, |cx| shows(cx, window, "chat-message-1"));
    focus_message(cx, window, 1);
    cx.simulate_keystrokes(window, "enter");
    cx.run_until_parked();
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()),
        Some("say hi".to_owned()),
        "Enter on the focused message copies its words"
    );
}

fn pretend_forks(cx: &mut TestAppContext, id: &ThreadId, before: &[u64]) {
    let forks = Forks::Session {
        before: before.iter().copied().collect(),
    };
    cx.update(|cx| {
        Workspace::global(cx).update(cx, |workspace, cx| {
            workspace.pretend_forks(id, forks, cx);
        });
    });
    cx.run_until_parked();
}

#[gpui::test]
fn message_menu_offers_edit_on_user_messages_without_fork_points(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat_with(
        cx,
        vec![
            EventKind::Message {
                role: Role::User,
                text: "first".into(),
                message_id: None,
                attachments: Vec::new(),
            },
            EventKind::Message {
                role: Role::Agent,
                text: "reply".into(),
                message_id: None,
                attachments: Vec::new(),
            },
            EventKind::Message {
                role: Role::User,
                text: "second".into(),
                message_id: None,
                attachments: Vec::new(),
            },
        ],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-message-3"));
    right_click(cx, window, "chat-message-1");
    wait_until(cx, |cx| shows(cx, window, "chat-message-1-edit"));
    assert!(shows(cx, window, "chat-message-1-copy"));
    press_key(cx, window, "escape");
    cx.run_until_parked();
    right_click(cx, window, "chat-message-3");
    wait_until(cx, |cx| shows(cx, window, "chat-message-3-edit"));
    press_key(cx, window, "escape");
    cx.run_until_parked();
    right_click(cx, window, "chat-message-2");
    wait_until(cx, |cx| shows(cx, window, "chat-message-2-copy"));
    assert!(
        !shows(cx, window, "chat-message-2-edit"),
        "the agent's reply has no edit item"
    );
}

#[gpui::test]
fn message_menu_offers_continue_on_a_reply_and_not_while_busy(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat(cx);
    let id = ThreadId("thr_chat".into());
    pretend_forks(cx, &id, &[1]);
    wait_until(cx, |cx| shows(cx, window, "chat-message-2"));
    right_click(cx, window, "chat-message-2");
    wait_until(cx, |cx| shows(cx, window, "chat-message-2-continue"));
    press_key(cx, window, "escape");
    cx.run_until_parked();
    answering(&id, cx);
    right_click(cx, window, "chat-message-2");
    wait_until(cx, |cx| shows(cx, window, "chat-message-2-copy"));
    assert!(
        !shows(cx, window, "chat-message-2-continue"),
        "a reply that is still running offers no continue"
    );
}

#[gpui::test]
fn non_fork_capable_thread_shows_edit_and_fork_hover(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat(cx);
    wait_until(cx, |cx| shows(cx, window, "chat-message-2"));
    focus_message(cx, window, 1);
    wait_until(cx, |cx| shows(cx, window, "chat-edit-1"));
    focus_message(cx, window, 2);
    wait_until(cx, |cx| shows(cx, window, "chat-fork-2"));
}

#[gpui::test]
fn message_menu_offers_continue_without_fork_points(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat(cx);
    wait_until(cx, |cx| shows(cx, window, "chat-message-2"));
    right_click(cx, window, "chat-message-2");
    wait_until(cx, |cx| shows(cx, window, "chat-message-2-continue"));
}

#[gpui::test]
fn shift_f10_edit_enter_opens_the_editor_focused_and_escape_returns_to_the_message(
    cx: &mut TestAppContext,
) {
    let (_kagan, window, _data) = show_chat(cx);
    let id = ThreadId("thr_chat".into());
    pretend_forks(cx, &id, &[1]);
    wait_until(cx, |cx| shows(cx, window, "chat-message-2"));
    focus_message(cx, window, 1);
    press_key(cx, window, "shift-f10");
    wait_until(cx, |cx| shows(cx, window, "chat-message-1-edit"));
    click(cx, window, "chat-message-1-edit");
    wait_until(cx, |cx| shows(cx, window, "chat-edit"));
    assert_eq!(
        focused_of(cx, window, "chat-edit-text"),
        Some(true),
        "the editor takes the keyboard with its text"
    );
    assert!(
        value_of(cx, window, "chat-edit-text").is_some_and(|text| text.contains("say hi")),
        "the editor opens on the message's own words"
    );
    press_key(cx, window, "escape");
    wait_until(cx, |cx| !shows(cx, window, "chat-edit"));
    assert_eq!(
        focused_of(cx, window, "chat-message-1"),
        Some(true),
        "escape hands the keyboard back to the message"
    );
}

#[gpui::test]
fn enter_in_the_editor_opens_a_confirm_with_cancel_focused_and_the_counts(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat(cx);
    let id = ThreadId("thr_chat".into());
    pretend_forks(cx, &id, &[1]);
    wait_until(cx, |cx| shows(cx, window, "chat-message-2"));
    click(cx, window, "chat-prompt");
    wait_until(cx, |cx| focused_of(cx, window, "chat-prompt") == Some(true));
    cx.dispatch_action(window, EditMessage);
    wait_until(cx, |cx| shows(cx, window, "chat-edit"));
    cx.simulate_keystrokes(window, "enter");
    wait_until(cx, |cx| shows(cx, window, "edit-rerun-confirm"));
    assert_eq!(
        focused_of(cx, window, "edit-rerun-cancel"),
        Some(true),
        "the safe answer holds the keyboard"
    );
    assert_eq!(
        value_of(cx, window, "edit-rerun-replies").as_deref(),
        Some("1 reply after it leaves this thread.")
    );
    assert!(shows(cx, window, "edit-rerun-files"));
    assert!(
        !shows(cx, window, "edit-rerun-waiting"),
        "no waiting message, no waiting line"
    );
    press_key(cx, window, "escape");
    wait_until(cx, |cx| !shows(cx, window, "edit-rerun-confirm"));
    assert_eq!(
        focused_of(cx, window, "chat-edit-text"),
        Some(true),
        "escape returns to the editor"
    );
}

#[gpui::test]
fn a_failed_edit_keeps_the_editor_and_its_note(cx: &mut TestAppContext) {
    let (_kagan, window, data) = show_chat(cx);
    let id = ThreadId("thr_chat".into());
    pretend_forks(cx, &id, &[1]);
    let store = kg_store::Store::open(data.path().join("kagan.sqlite3")).unwrap();
    let conversation: Conversation = "conv_1".parse().unwrap();
    store.set_conversation(&id, &conversation).unwrap();
    drop(store);
    wait_until(cx, |cx| shows(cx, window, "chat-message-2"));
    click(cx, window, "chat-prompt");
    wait_until(cx, |cx| focused_of(cx, window, "chat-prompt") == Some(true));
    cx.dispatch_action(window, EditMessage);
    wait_until(cx, |cx| shows(cx, window, "chat-edit"));
    cx.simulate_keystrokes(window, "enter");
    wait_until(cx, |cx| shows(cx, window, "edit-rerun-confirm"));
    click(cx, window, "edit-rerun-confirm");
    wait_until(cx, |cx| {
        value_of(cx, window, "chat-note").is_some_and(|note| note.contains("could not edit"))
    });
    assert_eq!(
        label(cx, window, "chat-note"),
        "Failed",
        "the failed edit reads as a failure"
    );
    assert!(
        shows(cx, window, "chat-edit"),
        "the editor stays with its text"
    );
    assert!(
        value_of(cx, window, "chat-edit-text").is_some_and(|text| text.contains("say hi")),
        "the kept editor keeps the words"
    );
}

#[gpui::test]
fn a_rewound_event_reloads_the_transcript(cx: &mut TestAppContext) {
    let (_kagan, window, data) = show_chat(cx);
    let id = ThreadId("thr_chat".into());
    wait_until(cx, |cx| shows(cx, window, "chat-message-2"));
    let mut store = kg_store::Store::open(data.path().join("kagan.sqlite3")).unwrap();
    store
        .append_events(
            &id,
            Timestamp(3),
            vec![EventKind::Rewound { before_seq: 2 }],
        )
        .unwrap();
    drop(store);
    emit(
        cx,
        Event {
            thread_id: id.clone(),
            seq: 3,
            at: Timestamp(3),
            kind: EventKind::Rewound { before_seq: 2 },
        },
    );
    wait_until(cx, |cx| !shows(cx, window, "chat-message-2"));
    assert!(
        shows(cx, window, "chat-message-1"),
        "the kept message stays while the rewound reply goes"
    );
}

#[gpui::test]
fn a_live_event_arriving_with_a_rewound_reload_is_kept(cx: &mut TestAppContext) {
    let (_kagan, window, data) = show_chat(cx);
    let id = ThreadId("thr_chat".into());
    wait_until(cx, |cx| shows(cx, window, "chat-message-2"));
    let mut store = kg_store::Store::open(data.path().join("kagan.sqlite3")).unwrap();
    store
        .append_events(
            &id,
            Timestamp(3),
            vec![EventKind::Rewound { before_seq: 2 }],
        )
        .unwrap();
    drop(store);
    emit(
        cx,
        Event {
            thread_id: id.clone(),
            seq: 3,
            at: Timestamp(3),
            kind: EventKind::Rewound { before_seq: 2 },
        },
    );
    emit(
        cx,
        Event {
            thread_id: id.clone(),
            seq: 4,
            at: Timestamp(4),
            kind: EventKind::Message {
                role: Role::User,
                text: "after rewind".into(),
                message_id: None,
                attachments: Vec::new(),
            },
        },
    );
    wait_until(cx, |cx| {
        value_of(cx, window, "chat-message-4").is_some_and(|text| text.contains("after rewind"))
    });
    assert!(
        shows(cx, window, "chat-message-1"),
        "the kept message stays while the live one joins"
    );
}
// Lane A: the composer's project chip opens a searchable card with the current project checked.
#[gpui::test]
fn the_composer_project_picker_moves_the_thread(cx: &mut TestAppContext) {
    let (_kagan, window, data) = show_chat_with(cx, Vec::new());
    let folder = data.path().join("second");
    std::fs::create_dir_all(&folder).unwrap();
    let target = super::add_project(cx, &folder).id;
    wait_until(cx, |cx| shows(cx, window, "chat-project"));
    click(cx, window, "chat-project");
    wait_until(cx, |cx| shows(cx, window, "chat-project-popover"));
    assert!(
        shows(cx, window, "chat-project-prj_kagan"),
        "every project lists, current included"
    );
    click(cx, window, &format!("chat-project-{}", target.0));
    wait_until(cx, |cx| {
        thread_record(cx, &ThreadId("thr_chat".into())).project_id == target
    });
}

// Lane A: picking the current project is a no-op that closes the card.
#[gpui::test]
fn picking_the_current_project_closes_the_picker(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat_with(cx, Vec::new());
    wait_until(cx, |cx| shows(cx, window, "chat-project"));
    click(cx, window, "chat-project");
    wait_until(cx, |cx| shows(cx, window, "chat-project-popover"));
    click(cx, window, "chat-project-prj_kagan");
    wait_until(cx, |cx| !shows(cx, window, "chat-project-popover"));
    assert_eq!(
        thread_record(cx, &ThreadId("thr_chat".into())).project_id.0,
        "prj_kagan"
    );
}

// Lane A: an @ thread pick becomes a structured pill, never raw @thread text.
#[gpui::test]
fn an_at_thread_pick_becomes_a_pill(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let parent = seed_thread(data.path(), Vec::new());
    seed_child(
        data.path(),
        &parent,
        "thr_child",
        "Fix the picker",
        ThreadStatus::Idle,
    );
    kg_store::Store::open(data.path().join("kagan.sqlite3"))
        .unwrap()
        .set_thread_status(&parent, ThreadStatus::Active, Timestamp(2))
        .unwrap();
    reveal(cx, window, &parent);
    wait_until(cx, |cx| shows(cx, window, "chat-prompt"));
    ui(
        cx,
        UiOp::Type {
            text: "@".into(),
            window: 0,
        },
    );
    wait_until(cx, |cx| shows(cx, window, "chat-thread-row-thr_child"));
    ui(
        cx,
        UiOp::Key {
            keystroke: "enter".into(),
            window: 0,
        },
    );
    wait_until(cx, |cx| shows(cx, window, "chat-thread-refs"));
    assert_eq!(
        value_of(cx, window, "chat-prompt").as_deref(),
        Some(""),
        "the @token leaves the box with the pill above it"
    );
    assert!(
        shows(cx, window, "chat-thread-ref-0"),
        "the picked thread draws its pill"
    );
}

// Lane A: Backspace at caret 0 pops the last pill.
#[gpui::test]
fn backspace_at_caret_zero_pops_the_last_pill(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let parent = seed_thread(data.path(), Vec::new());
    seed_child(
        data.path(),
        &parent,
        "thr_child",
        "Fix the picker",
        ThreadStatus::Idle,
    );
    kg_store::Store::open(data.path().join("kagan.sqlite3"))
        .unwrap()
        .set_thread_status(&parent, ThreadStatus::Active, Timestamp(2))
        .unwrap();
    reveal(cx, window, &parent);
    wait_until(cx, |cx| shows(cx, window, "chat-prompt"));
    ui(
        cx,
        UiOp::Type {
            text: "@".into(),
            window: 0,
        },
    );
    wait_until(cx, |cx| shows(cx, window, "chat-thread-row-thr_child"));
    ui(
        cx,
        UiOp::Key {
            keystroke: "enter".into(),
            window: 0,
        },
    );
    wait_until(cx, |cx| shows(cx, window, "chat-thread-refs"));
    ui(
        cx,
        UiOp::Key {
            keystroke: "backspace".into(),
            window: 0,
        },
    );
    wait_until(cx, |cx| !shows(cx, window, "chat-thread-refs"));
}

// Lane A: the pill's remove button clears it.
#[gpui::test]
fn the_thread_pill_remove_button_clears_it(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let parent = seed_thread(data.path(), Vec::new());
    seed_child(
        data.path(),
        &parent,
        "thr_child",
        "Fix the picker",
        ThreadStatus::Idle,
    );
    kg_store::Store::open(data.path().join("kagan.sqlite3"))
        .unwrap()
        .set_thread_status(&parent, ThreadStatus::Active, Timestamp(2))
        .unwrap();
    reveal(cx, window, &parent);
    wait_until(cx, |cx| shows(cx, window, "chat-prompt"));
    ui(
        cx,
        UiOp::Type {
            text: "@".into(),
            window: 0,
        },
    );
    wait_until(cx, |cx| shows(cx, window, "chat-thread-row-thr_child"));
    ui(
        cx,
        UiOp::Key {
            keystroke: "enter".into(),
            window: 0,
        },
    );
    wait_until(cx, |cx| {
        shows(cx, window, "chat-thread-ref-0-remove-button")
    });
    click(cx, window, "chat-thread-ref-0-remove-button");
    wait_until(cx, |cx| !shows(cx, window, "chat-thread-refs"));
}

// Lane A: pasting a thread id becomes a pill, while normal text pastes as text.
#[gpui::test]
fn a_pasted_thread_id_becomes_a_pill(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let parent = seed_thread(data.path(), Vec::new());
    seed_sibling(data.path(), "thr_pasted");
    reveal(cx, window, &parent);
    wait_until(cx, |cx| shows(cx, window, "chat-prompt"));
    click(cx, window, "chat-prompt");
    cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_string("thr_pasted".into())));
    press_key(cx, window, "secondary-v");
    wait_until(cx, |cx| shows(cx, window, "chat-thread-refs"));
    assert_eq!(
        value_of(cx, window, "chat-prompt").as_deref(),
        Some(""),
        "the pasted id never lands in the text"
    );
}

// Lane A: a bare thread id in a message renders a live pill that jumps to the thread.
#[gpui::test]
fn a_bare_thread_id_in_a_message_jumps_to_the_thread(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let parent = seed_thread(
        data.path(),
        vec![EventKind::Message {
            role: Role::User,
            text: "see thr_sibling".into(),
            message_id: None,
            attachments: Vec::new(),
        }],
    );
    let sibling = seed_sibling(data.path(), "thr_sibling");
    cx.update(|cx| {
        crate::kagan::chat::seed(&sibling, "sibling words".into(), cx);
    });
    kg_store::Store::open(data.path().join("kagan.sqlite3"))
        .unwrap()
        .set_thread_status(&parent, ThreadStatus::Active, Timestamp(2))
        .unwrap();
    reveal(cx, window, &parent);
    wait_until(cx, |cx| shows(cx, window, "chat-thread-ref-1-0"));
    assert_eq!(
        label(cx, window, "chat-thread-ref-1-0"),
        "Thread Chat",
        "the pill live-resolves the sibling title"
    );
    click(cx, window, "chat-thread-ref-1-0");
    wait_until(cx, |cx| {
        value_of(cx, window, "chat-prompt").as_deref() == Some("sibling words")
    });
    let _ = kagan;
}

// Lane A r2: the composer project card always offers `+ Add project`, and a click takes it.
#[gpui::test]
fn the_composer_project_footer_adds_a_project(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let id = seed_running_thread(data.path(), Vec::new());
    reveal(cx, window, &id);
    wait_until(cx, |cx| shows(cx, window, "chat-project"));
    click(cx, window, "chat-project");
    wait_until(cx, |cx| shows(cx, window, "chat-project-popover"));
    assert!(
        shows(cx, window, "chat-project-add"),
        "the footer lists with the rows"
    );
    click(cx, window, "chat-project-add");
    wait_until(cx, |cx| !shows(cx, window, "chat-project-popover"));
}

// Lane A r2: the composer project footer takes the keyboard: Down walks past the last row onto
// it, and Enter takes it.
#[gpui::test]
fn the_composer_project_footer_takes_the_keyboard(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let id = seed_running_thread(data.path(), Vec::new());
    reveal(cx, window, &id);
    wait_until(cx, |cx| shows(cx, window, "chat-project"));
    click(cx, window, "chat-project");
    wait_until(cx, |cx| shows(cx, window, "chat-project-popover"));
    cx.simulate_keystrokes(window, "tab");
    cx.run_until_parked();
    assert_eq!(
        selected_of(cx, window, "chat-project-prj_kagan"),
        Some(false),
        "Tab leaves the first row"
    );
    cx.simulate_keystrokes(window, "down");
    cx.run_until_parked();
    assert_eq!(
        selected_of(cx, window, "chat-project-add"),
        Some(true),
        "Down past the last row lands on the footer"
    );
    cx.simulate_keystrokes(window, "enter");
    wait_until(cx, |cx| !shows(cx, window, "chat-project-popover"));
}

// Lane A r2: a search with no matches still offers `+ Add project`, and Enter takes it.
#[gpui::test]
fn the_composer_project_footer_survives_an_empty_search(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let id = seed_running_thread(data.path(), Vec::new());
    reveal(cx, window, &id);
    wait_until(cx, |cx| shows(cx, window, "chat-project"));
    click(cx, window, "chat-project");
    wait_until(cx, |cx| shows(cx, window, "chat-project-popover"));
    cx.simulate_input(window, "zzz");
    wait_until(cx, |cx| shows(cx, window, "chat-project-empty"));
    assert!(
        shows(cx, window, "chat-project-add"),
        "an empty search still offers a way out"
    );
    cx.simulate_keystrokes(window, "enter");
    wait_until(cx, |cx| !shows(cx, window, "chat-project-popover"));
}

// Lane A r2: the project search reads the disambiguating parent suffix, not just the name.
#[gpui::test]
fn the_composer_project_search_finds_a_parent_suffix(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let id = seed_running_thread(data.path(), Vec::new());
    for leaf in ["a/same", "b/same"] {
        let folder = data.path().join(leaf);
        std::fs::create_dir_all(&folder).unwrap();
        super::add_project(cx, &folder);
    }
    reveal(cx, window, &id);
    wait_until(cx, |cx| shows(cx, window, "chat-project"));
    click(cx, window, "chat-project");
    wait_until(cx, |cx| shows(cx, window, "chat-project-popover"));
    cx.simulate_input(window, "b");
    cx.run_until_parked();
    let ids: Vec<String> = cx.read(|cx| {
        kg_core::Workspace::global(cx)
            .read(cx)
            .sidebar(cx)
            .projects
            .iter()
            .map(|project| project.id.0.clone())
            .collect()
    });
    let listed: Vec<String> = ids
        .into_iter()
        .filter(|id| shows(cx, window, &format!("chat-project-{id}")))
        .collect();
    assert_eq!(
        listed.len(),
        1,
        "only the b/same project matches: {listed:?}"
    );
    assert_eq!(
        label(cx, window, &format!("chat-project-{}", listed[0])),
        "same · b",
        "the row names the project with its suffix"
    );
}

// Lane A r2: an archived thread's project chip is disabled and opens nothing.
#[gpui::test]
fn the_archived_project_chip_is_disabled(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let id = seed_running_thread(data.path(), Vec::new());
    reveal(cx, window, &id);
    wait_until(cx, |cx| shows(cx, window, "chat-project"));
    let task = cx.update(|cx| {
        kg_core::Workspace::dispatch(Op::Thread(ThreadOp::Archive { id: id.clone() }), cx)
    });
    cx.foreground_executor().block_test(task).unwrap();
    wait_until(cx, |cx| disabled(cx, window, "chat-project") == Some(true));
    click(cx, window, "chat-project");
    cx.run_until_parked();
    assert!(
        !shows(cx, window, "chat-project-popover"),
        "a disabled chip opens no card"
    );
}

// Lane A r2: Escape closes the project card and hands the keyboard back to the chip.
#[gpui::test]
fn escape_from_the_project_card_returns_to_the_chip(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let id = seed_running_thread(data.path(), Vec::new());
    reveal(cx, window, &id);
    wait_until(cx, |cx| shows(cx, window, "chat-project"));
    click(cx, window, "chat-project");
    wait_until(cx, |cx| shows(cx, window, "chat-project-popover"));
    cx.simulate_keystrokes(window, "escape");
    wait_until(cx, |cx| !shows(cx, window, "chat-project-popover"));
    assert_eq!(
        focused_of(cx, window, "chat-project"),
        Some(true),
        "the keyboard is back on the chip"
    );
}

// Lane A r2: a picked thread pill joins the draft across a thread switch.
#[gpui::test]
fn a_thread_pill_joins_the_draft_across_a_switch(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let first = seed_running_thread(data.path(), Vec::new());
    let second = seed_sibling(data.path(), "thr_elsewhere");
    seed_child(
        data.path(),
        &first,
        "thr_child",
        "Fix the picker",
        ThreadStatus::Idle,
    );
    reveal(cx, window, &first);
    wait_until(cx, |cx| shows(cx, window, "chat-prompt"));
    ui(
        cx,
        UiOp::Type {
            text: "@".into(),
            window: 0,
        },
    );
    wait_until(cx, |cx| shows(cx, window, "chat-thread-row-thr_child"));
    ui(
        cx,
        UiOp::Key {
            keystroke: "enter".into(),
            window: 0,
        },
    );
    wait_until(cx, |cx| shows(cx, window, "chat-thread-refs"));
    cx.simulate_input(window, "see this");
    wait_until(cx, |cx| {
        value_of(cx, window, "chat-prompt").as_deref() == Some("see this")
    });
    wait_until(cx, |cx| shows(cx, window, &format!("thread-{}", second.0)));
    click(cx, window, &format!("thread-{}", second.0));
    wait_until(cx, |cx| {
        cx.update(|cx| kagan.read(cx).shown_thread(cx)) == Some(second.clone())
    });
    wait_until(cx, |cx| shows(cx, window, "chat-prompt"));
    assert_eq!(
        value_of(cx, window, "chat-prompt").as_deref(),
        Some(""),
        "another thread brings no draft with it"
    );
    click(cx, window, &format!("thread-{}", first.0));
    wait_until(cx, |cx| {
        cx.update(|cx| kagan.read(cx).shown_thread(cx)) == Some(first.clone())
    });
    wait_until(cx, |cx| shows(cx, window, "chat-prompt"));
    assert_eq!(
        value_of(cx, window, "chat-prompt").as_deref(),
        Some("see this"),
        "the words came back to their thread"
    );
    assert!(
        shows(cx, window, "chat-thread-refs"),
        "the pill came back with them"
    );
}

// Lane A r2: a mention-only prompt enables Send.
#[gpui::test]
fn a_mention_only_prompt_enables_send(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let parent = seed_running_thread(data.path(), Vec::new());
    seed_child(
        data.path(),
        &parent,
        "thr_child",
        "Fix the picker",
        ThreadStatus::Idle,
    );
    reveal(cx, window, &parent);
    wait_until(cx, |cx| shows(cx, window, "chat-prompt"));
    wait_until(cx, |cx| disabled(cx, window, "chat-send") == Some(true));
    ui(
        cx,
        UiOp::Type {
            text: "@".into(),
            window: 0,
        },
    );
    wait_until(cx, |cx| shows(cx, window, "chat-thread-row-thr_child"));
    ui(
        cx,
        UiOp::Key {
            keystroke: "enter".into(),
            window: 0,
        },
    );
    wait_until(cx, |cx| shows(cx, window, "chat-thread-refs"));
    wait_until(cx, |cx| disabled(cx, window, "chat-send") == Some(false));
}

// Lane A r2: ten files and a thread pill queue together behind a running turn.
#[gpui::test]
fn ten_files_and_a_thread_pill_queue_together(cx: &mut TestAppContext) {
    let (kagan, window, data, id) = answering_chat(cx);
    let mut paths = Vec::new();
    for index in 0..10 {
        let file = data.path().join(format!("note-{index}.txt"));
        std::fs::write(&file, "hello\n").unwrap();
        paths.push(file);
    }
    let chat = cx
        .update(|cx| kagan.read(cx).shown_chat())
        .expect("the chat on screen");
    for chunk in paths.chunks(5) {
        let chunk = chunk.to_vec();
        cx.update_window(window, |_, window, cx| {
            chat.update(cx, |chat, cx| chat.attach_paths(chunk, window, cx));
        })
        .unwrap();
    }
    wait_until(cx, |cx| shows(cx, window, "chat-attach-item-9"));
    seed_sibling(data.path(), "thr_other");
    reveal(cx, window, &id);
    wait_until(cx, |cx| shows(cx, window, "chat-prompt"));
    click(cx, window, "chat-prompt");
    ui(
        cx,
        UiOp::Type {
            text: "@".into(),
            window: 0,
        },
    );
    wait_until(cx, |cx| shows(cx, window, "chat-thread-row-thr_other"));
    ui(
        cx,
        UiOp::Key {
            keystroke: "enter".into(),
            window: 0,
        },
    );
    wait_until(cx, |cx| shows(cx, window, "chat-thread-refs"));
    wait_until(cx, |cx| disabled(cx, window, "chat-send") == Some(false));
    click(cx, window, "chat-send");
    wait_until(cx, |cx| shows(cx, window, "chat-queue-1"));
    let queued = cx.read(|cx| kg_core::Workspace::global(cx).read(cx).queued(&id).to_vec());
    assert_eq!(queued.len(), 1, "the send waited its turn");
    assert_eq!(
        queued[0].attachments.len(),
        11,
        "ten files and one thread pill ride together"
    );
    let _ = kagan;
}

// Lane A r2: Enter on a message thread pill jumps to the thread instead of copying the message.
#[gpui::test]
fn enter_on_a_message_thread_pill_jumps_instead_of_copying(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let parent = seed_thread(
        data.path(),
        vec![EventKind::Message {
            role: Role::User,
            text: "see thr_sibling".into(),
            message_id: None,
            attachments: Vec::new(),
        }],
    );
    let sibling = seed_sibling(data.path(), "thr_sibling");
    cx.update(|cx| {
        crate::kagan::chat::seed(&sibling, "sibling words".into(), cx);
    });
    kg_store::Store::open(data.path().join("kagan.sqlite3"))
        .unwrap()
        .set_thread_status(&parent, ThreadStatus::Active, Timestamp(2))
        .unwrap();
    reveal(cx, window, &parent);
    wait_until(cx, |cx| shows(cx, window, "chat-thread-ref-1-0"));
    cx.write_to_clipboard(ClipboardItem::new_string("before".into()));
    focus_message(cx, window, 1);
    for _ in 0..10 {
        if focused_of(cx, window, "chat-thread-ref-1-0") == Some(true) {
            break;
        }
        cx.simulate_keystrokes(window, "tab");
        cx.run_until_parked();
    }
    assert_eq!(
        focused_of(cx, window, "chat-thread-ref-1-0"),
        Some(true),
        "Tab from the message reaches its pill"
    );
    cx.simulate_keystrokes(window, "enter");
    wait_until(cx, |cx| {
        value_of(cx, window, "chat-prompt").as_deref() == Some("sibling words")
    });
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()),
        Some("before".into()),
        "Enter jumped instead of copying the message"
    );
    let _ = kagan;
}

// Lane A r2: Enter on the composer pill's remove button clears it.
#[gpui::test]
fn enter_on_the_composer_remove_button_clears_the_pill(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let parent = seed_running_thread(data.path(), Vec::new());
    seed_child(
        data.path(),
        &parent,
        "thr_child",
        "Fix the picker",
        ThreadStatus::Idle,
    );
    reveal(cx, window, &parent);
    wait_until(cx, |cx| shows(cx, window, "chat-prompt"));
    ui(
        cx,
        UiOp::Type {
            text: "@".into(),
            window: 0,
        },
    );
    wait_until(cx, |cx| shows(cx, window, "chat-thread-row-thr_child"));
    ui(
        cx,
        UiOp::Key {
            keystroke: "enter".into(),
            window: 0,
        },
    );
    wait_until(cx, |cx| {
        shows(cx, window, "chat-thread-ref-0-remove-button")
    });
    click(cx, window, "chat-prompt");
    for _ in 0..10 {
        if focused_of(cx, window, "chat-thread-ref-0-remove-button") == Some(true) {
            break;
        }
        cx.simulate_keystrokes(window, "shift-tab");
        cx.run_until_parked();
    }
    assert_eq!(
        focused_of(cx, window, "chat-thread-ref-0-remove-button"),
        Some(true),
        "Shift+Tab from the box reaches the remove button"
    );
    press_key(cx, window, "enter");
    wait_until(cx, |cx| !shows(cx, window, "chat-thread-refs"));
}

#[cfg(unix)]
fn handoff_bin(data: &std::path::Path, agents: &[&str]) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt as _;
    let bin = data.join("handoff-bin");
    std::fs::create_dir_all(&bin).unwrap();
    for agent in agents {
        let path = bin.join(agent);
        // Stay up until the test closes the pipes, so the thread outlives its first prompt.
        std::fs::write(&path, "#!/bin/sh\nexec cat >/dev/null\n").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    bin
}

#[cfg(unix)]
fn use_handoff_bin(cx: &mut TestAppContext, bin: &std::path::Path) {
    cx.update(|cx| {
        Workspace::global(cx).update(cx, |workspace, _| {
            workspace.use_program_environment(bin, std::path::Path::new("/bin/sh"));
        });
    });
}

#[cfg(unix)]
fn seed_provider_thread(
    data: &std::path::Path,
    id: &str,
    provider: &str,
    events: Vec<EventKind>,
) -> ThreadId {
    let store = kg_store::Store::open(data.join("kagan.sqlite3")).unwrap();
    let id = ThreadId(id.into());
    store
        .put_thread(&Thread {
            id: id.clone(),
            project_id: kg_domain::ProjectId("prj_kagan".into()),
            environment_id: None,
            title: id.0.clone(),
            title_locked: false,
            provider: provider.into(),
            link: Link::Acp,
            status: ThreadStatus::Idle,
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
    if !events.is_empty() {
        let mut store = store;
        store.append_events(&id, Timestamp(1), events).unwrap();
    }
    id
}

#[cfg(unix)]
fn show_handoff_chat(
    cx: &mut TestAppContext,
    agents: &[&str],
    codex_models: Vec<EventKind>,
) -> (
    Entity<crate::kagan::Kagan>,
    AnyWindowHandle,
    tempfile::TempDir,
    ThreadId,
) {
    let (kagan, window, data) = open(cx);
    let bin = handoff_bin(data.path(), agents);
    use_handoff_bin(cx, &bin);
    let id = seed_provider_thread(
        data.path(),
        "thr_chat",
        "claude",
        vec![model(
            "opus",
            &[("opus", "Opus 5.5"), ("sonnet", "Sonnet 5.5")],
        )],
    );
    if !codex_models.is_empty() {
        seed_provider_thread(data.path(), "thr_codex", "codex", codex_models);
    }
    set_status(data.path(), &id, ThreadStatus::Active);
    reveal(cx, window, &id);
    (kagan, window, data, id)
}

#[cfg(unix)]
fn open_handoff_menu(cx: &mut TestAppContext, window: AnyWindowHandle) {
    wait_until(cx, |cx| shows(cx, window, "chat-model-chip"));
    click(cx, window, "chat-model-chip");
    wait_until(cx, |cx| shows(cx, window, "chat-option-overlay"));
}

#[cfg(unix)]
fn select_handoff_provider(cx: &mut TestAppContext, window: AnyWindowHandle, provider: &str) {
    let tab = format!("chat-option-provider-{provider}");
    wait_until(cx, |cx| shows(cx, window, &tab));
    click(cx, window, &tab);
}

#[cfg(unix)]
#[gpui::test]
fn handoff_picker_groups_providers_and_searches_them(cx: &mut TestAppContext) {
    let (_kagan, window, _data, _id) = show_handoff_chat(
        cx,
        &["claude", "codex", "opencode"],
        vec![model("gpt", &[("gpt", "Gpt 4")])],
    );
    open_handoff_menu(cx, window);
    wait_until(cx, |cx| shows(cx, window, "chat-option-provider-codex"));
    assert!(
        shows(cx, window, "chat-option-row-model-opus")
            && shows(cx, window, "chat-option-row-model-sonnet")
            && !shows(cx, window, "chat-option-row-codex-gpt")
            && !shows(cx, window, "chat-option-row-opencode-default"),
        "opening on the current provider shows only its models"
    );
    select_handoff_provider(cx, window, "codex");
    wait_until(cx, |cx| shows(cx, window, "chat-option-row-codex-gpt"));
    assert!(
        shows(cx, window, "chat-option-group-codex")
            && !shows(cx, window, "chat-option-row-model-opus"),
        "picking another provider tab shows its models under a handoff header"
    );
    select_handoff_provider(cx, window, "opencode");
    wait_until(cx, |cx| {
        shows(cx, window, "chat-option-row-opencode-default")
    });
    assert!(
        shows(cx, window, "chat-option-group-opencode"),
        "a never-run installed provider offers its default model"
    );
    select_handoff_provider(cx, window, "claude");
    wait_until(cx, |cx| shows(cx, window, "chat-option-row-model-opus"));
    cx.simulate_input(window, "gpt");
    cx.run_until_parked();
    wait_until(cx, |cx| {
        shows(cx, window, "chat-option-row-codex-gpt")
            && !shows(cx, window, "chat-option-row-model-opus")
            && !shows(cx, window, "chat-option-row-opencode-default")
    });
    assert_eq!(
        value_of(cx, window, "chat-option-count").as_deref(),
        Some("1 of 4"),
        "the search spans providers and models"
    );
}

#[cfg(unix)]
#[gpui::test]
fn continue_opens_the_new_thread_with_its_prompt_focused(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt as _;

    let (kagan, window, data) = open(cx);
    let environment = kg_domain::EnvironmentId("env_1".into());
    let id = seed_thread_in(data.path(), Some(environment), chat_messages());
    let store = kg_store::Store::open(data.path().join("kagan.sqlite3")).unwrap();
    let conversation: Conversation = "conv_1".parse().unwrap();
    store.set_conversation(&id, &conversation).unwrap();
    drop(store);
    let state = data.path().join("standin");
    std::fs::create_dir_all(state.join("sessions")).unwrap();
    std::fs::write(
        state.join("sessions").join("conv_1.json"),
        r#"[{"id": "u1", "text": "say hi"}]"#,
    )
    .unwrap();
    let bin = data.path().join("no-home").join(".opencode").join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let standin =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/acp-standin.py");
    std::fs::write(
        bin.join("opencode"),
        format!(
            "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo stand-in; exit 0; fi\nexec python3 {} --fork --state {} \"$@\"\n",
            standin.display(),
            state.display(),
        ),
    )
    .unwrap();
    std::fs::set_permissions(bin.join("opencode"), std::fs::Permissions::from_mode(0o755)).unwrap();
    reveal(cx, window, &id);
    wait_until(cx, |cx| shows(cx, window, "chat-message-2"));
    pretend_forks(cx, &id, &[1]);
    click(cx, window, "chat-prompt");
    wait_until(cx, |cx| focused_of(cx, window, "chat-prompt") == Some(true));
    cx.dispatch_action(window, ContinueInNewThread);
    wait_until(cx, |cx| shown(cx, &kagan).is_some_and(|shown| shown != id));
    assert_eq!(
        focused_of(cx, window, "chat-prompt"),
        Some(true),
        "the new thread lands with its prompt box focused"
    );
}

#[gpui::test]
fn the_fork_chords_hint_when_nothing_qualifies(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat_with(cx, Vec::new());
    wait_until(cx, |cx| shows(cx, window, "chat-transcript"));
    click(cx, window, "chat-prompt");
    wait_until(cx, |cx| focused_of(cx, window, "chat-prompt") == Some(true));
    cx.dispatch_action(window, EditMessage);
    wait_until(cx, |cx| {
        value_of(cx, window, "chat-note")
            .is_some_and(|note| note.contains("cannot fork this conversation"))
    });
    cx.dispatch_action(window, ContinueInNewThread);
    wait_until(cx, |cx| {
        value_of(cx, window, "chat-note").is_some_and(|note| note.contains("Nothing to continue"))
    });
}
#[cfg(unix)]
#[gpui::test]
fn picking_an_external_model_enters_handoff_with_a_seeded_prefix(cx: &mut TestAppContext) {
    let (_kagan, window, _data, _id) = show_handoff_chat(cx, &["claude", "codex"], Vec::new());
    open_handoff_menu(cx, window);
    select_handoff_provider(cx, window, "codex");
    wait_until(cx, |cx| shows(cx, window, "chat-option-row-codex-default"));
    click(cx, window, "chat-option-row-codex-default");
    wait_until(cx, |cx| shows(cx, window, "chat-handoff-bar"));
    assert!(
        shows(cx, window, "chat-thread-ref-0"),
        "the source thread rides along as a pill"
    );
    assert_eq!(
        value_of(cx, window, "chat-prompt").as_deref(),
        Some("Continue from "),
        "an empty box is seeded so the new thread knows where to continue"
    );
    assert!(
        shows(cx, window, "chat-handoff-submit") && !shows(cx, window, "chat-send-button"),
        "the commit button becomes the new-thread one"
    );
    assert_eq!(
        value_of(cx, window, "chat-model-chip").as_deref(),
        Some("Codex · Default"),
        "the chip names the handoff target"
    );
}

#[cfg(unix)]
#[gpui::test]
fn handoff_keeps_a_typed_draft_instead_of_seeding(cx: &mut TestAppContext) {
    let (kagan, window, _data, _id) = show_handoff_chat(cx, &["claude", "codex"], Vec::new());
    let chat = cx
        .update(|cx| kagan.read(cx).chat_view())
        .expect("the chat on screen");
    cx.update_window(window, |_, window, cx| {
        chat.update(cx, |chat, cx| {
            chat.set_draft("migrate this".into(), window, cx);
        });
    })
    .unwrap();
    cx.run_until_parked();
    open_handoff_menu(cx, window);
    select_handoff_provider(cx, window, "codex");
    wait_until(cx, |cx| shows(cx, window, "chat-option-row-codex-default"));
    click(cx, window, "chat-option-row-codex-default");
    wait_until(cx, |cx| shows(cx, window, "chat-handoff-bar"));
    assert_eq!(
        value_of(cx, window, "chat-prompt").as_deref(),
        Some("migrate this"),
        "typed words survive the handoff"
    );
}

#[cfg(unix)]
#[gpui::test]
fn handoff_exits_through_dismiss_pill_and_current_pick(cx: &mut TestAppContext) {
    let (_kagan, window, _data, _id) = show_handoff_chat(cx, &["claude", "codex"], Vec::new());
    open_handoff_menu(cx, window);
    select_handoff_provider(cx, window, "codex");
    wait_until(cx, |cx| shows(cx, window, "chat-option-row-codex-default"));
    click(cx, window, "chat-option-row-codex-default");
    wait_until(cx, |cx| shows(cx, window, "chat-handoff-bar"));

    click(cx, window, "chat-handoff-dismiss");
    wait_until(cx, |cx| !shows(cx, window, "chat-handoff-bar"));
    assert!(
        !shows(cx, window, "chat-thread-ref-0") && !shows(cx, window, "chat-handoff-submit"),
        "dismissing drops the pill and brings back Send"
    );
    assert_eq!(
        value_of(cx, window, "chat-prompt").as_deref(),
        Some(""),
        "the auto-seeded prefix leaves with the handoff"
    );

    open_handoff_menu(cx, window);
    select_handoff_provider(cx, window, "codex");
    wait_until(cx, |cx| shows(cx, window, "chat-option-row-codex-default"));
    click(cx, window, "chat-option-row-codex-default");
    wait_until(cx, |cx| shows(cx, window, "chat-handoff-bar"));
    click(cx, window, "chat-thread-ref-0-remove-button");
    wait_until(cx, |cx| !shows(cx, window, "chat-handoff-bar"));
    assert!(
        !shows(cx, window, "chat-handoff-submit"),
        "removing the source pill ends the handoff too"
    );

    open_handoff_menu(cx, window);
    select_handoff_provider(cx, window, "codex");
    wait_until(cx, |cx| shows(cx, window, "chat-option-row-codex-default"));
    click(cx, window, "chat-option-row-codex-default");
    wait_until(cx, |cx| shows(cx, window, "chat-handoff-bar"));
    open_handoff_menu(cx, window);
    select_handoff_provider(cx, window, "claude");
    wait_until(cx, |cx| shows(cx, window, "chat-option-row-model-sonnet"));
    click(cx, window, "chat-option-row-model-sonnet");
    wait_until(cx, |cx| !shows(cx, window, "chat-handoff-bar"));
    assert!(
        !shows(cx, window, "chat-handoff-submit"),
        "picking the current provider returns to a normal send"
    );
}

#[cfg(unix)]
#[gpui::test]
fn handoff_submit_starts_a_new_thread_and_selects_it(cx: &mut TestAppContext) {
    let (kagan, window, data, id) = show_handoff_chat(cx, &["claude", "opencode"], Vec::new());
    let _ = &data;
    open_handoff_menu(cx, window);
    select_handoff_provider(cx, window, "opencode");
    wait_until(cx, |cx| {
        shows(cx, window, "chat-option-row-opencode-default")
    });
    click(cx, window, "chat-option-row-opencode-default");
    wait_until(cx, |cx| shows(cx, window, "chat-handoff-submit"));
    click(cx, window, "chat-handoff-submit");
    wait_until(cx, |cx| {
        cx.read(|cx| {
            Workspace::global(cx)
                .read(cx)
                .thread_records(cx)
                .iter()
                .any(|thread| thread.provider == "opencode" && thread.id != id)
        })
    });
    let next = cx.read(|cx| {
        Workspace::global(cx)
            .read(cx)
            .thread_records(cx)
            .into_iter()
            .find(|thread| thread.provider == "opencode" && thread.id != id)
            .expect("the handoff thread")
            .id
    });
    wait_until(cx, |cx| {
        cx.read(|cx| kagan.read(cx).shown_thread(cx)) == Some(next.clone())
    });
    let sent = cx
        .foreground_executor()
        .block_test(cx.update(|cx| {
            Workspace::dispatch(
                Op::Thread(ThreadOp::Events {
                    id: next.clone(),
                    after_seq: None,
                    before_seq: None,
                    limit: None,
                    order: None,
                    kind: None,
                    all: true,
                }),
                cx,
            )
        }))
        .unwrap();
    let kg_domain::OpResult::Events(events) = sent else {
        panic!("events");
    };
    let user = events
        .iter()
        .find_map(|event| match &event.kind {
            EventKind::Message {
                role: Role::User,
                text,
                attachments,
                ..
            } => Some((text.clone(), attachments.clone())),
            _ => None,
        })
        .expect("the prompt reaches the new thread");
    assert_eq!(user.0, "Continue from", "the prompt reaches the new thread");
    assert!(
        user.1.iter().any(|attachment| matches!(
            attachment,
            Attachment::Mention { uri, .. } if uri == &format!("kg://thread/{}", id.0)
        )),
        "the new thread gets the source thread as a mention"
    );
    wait_until(cx, |cx| !shows(cx, window, "chat-handoff-bar"));
}

#[cfg(unix)]
#[gpui::test]
fn handoff_submit_failure_keeps_state_and_shows_a_note(cx: &mut TestAppContext) {
    let (_kagan, window, _data, _id) = show_handoff_chat(cx, &["claude", "codex"], Vec::new());
    open_handoff_menu(cx, window);
    select_handoff_provider(cx, window, "codex");
    wait_until(cx, |cx| shows(cx, window, "chat-option-row-codex-default"));
    click(cx, window, "chat-option-row-codex-default");
    wait_until(cx, |cx| shows(cx, window, "chat-handoff-submit"));
    click(cx, window, "chat-handoff-submit");
    wait_until(cx, |cx| {
        value_of(cx, window, "chat-note")
            .is_some_and(|text| text.contains("npx") && text.contains("was not found"))
    });
    assert!(
        shows(cx, window, "chat-handoff-bar") && shows(cx, window, "chat-thread-ref-0"),
        "a failed launch keeps the handoff and its pill"
    );
    assert_eq!(
        value_of(cx, window, "chat-prompt").as_deref(),
        Some("Continue from "),
        "a failed launch keeps the prompt"
    );
}

#[cfg(unix)]
#[gpui::test]
fn stopped_thread_keeps_chip_and_hands_off_through_submit(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let bin = handoff_bin(data.path(), &["claude", "opencode"]);
    use_handoff_bin(cx, &bin);
    let id = seed_provider_thread(
        data.path(),
        "thr_chat",
        "claude",
        vec![model(
            "opus",
            &[("opus", "Opus 5.5"), ("sonnet", "Sonnet 5.5")],
        )],
    );
    reveal(cx, window, &id);
    wait_until(cx, |cx| shows(cx, window, "chat-model-chip"));
    wait_until(cx, |cx| disabled(cx, window, "chat-prompt") == Some(true));
    assert!(
        shows(cx, window, "chat-model-chip"),
        "a stopped thread still opens the picker"
    );
    open_handoff_menu(cx, window);
    select_handoff_provider(cx, window, "opencode");
    wait_until(cx, |cx| {
        shows(cx, window, "chat-option-row-opencode-default")
    });
    click(cx, window, "chat-option-row-opencode-default");
    wait_until(cx, |cx| shows(cx, window, "chat-handoff-bar"));
    assert_eq!(
        disabled(cx, window, "chat-prompt"),
        Some(false),
        "the handoff prompt is editable on a stopped thread"
    );
    click(cx, window, "chat-handoff-dismiss");
    wait_until(cx, |cx| !shows(cx, window, "chat-handoff-bar"));
    assert_eq!(
        disabled(cx, window, "chat-prompt"),
        Some(true),
        "dismissing returns the stopped box to read-only"
    );
    open_handoff_menu(cx, window);
    select_handoff_provider(cx, window, "opencode");
    wait_until(cx, |cx| {
        shows(cx, window, "chat-option-row-opencode-default")
    });
    click(cx, window, "chat-option-row-opencode-default");
    wait_until(cx, |cx| shows(cx, window, "chat-handoff-submit"));
    click(cx, window, "chat-handoff-submit");
    wait_until(cx, |cx| {
        cx.read(|cx| {
            Workspace::global(cx)
                .read(cx)
                .thread_records(cx)
                .iter()
                .any(|thread| thread.provider == "opencode" && thread.id != id)
        })
    });
    wait_until(cx, |cx| !shows(cx, window, "chat-handoff-bar"));
}

#[cfg(unix)]
#[gpui::test]
fn switching_handoff_target_keeps_typed_text(cx: &mut TestAppContext) {
    let (kagan, window, _data, _id) =
        show_handoff_chat(cx, &["claude", "codex", "opencode"], Vec::new());
    open_handoff_menu(cx, window);
    select_handoff_provider(cx, window, "codex");
    wait_until(cx, |cx| shows(cx, window, "chat-option-row-codex-default"));
    click(cx, window, "chat-option-row-codex-default");
    wait_until(cx, |cx| shows(cx, window, "chat-handoff-bar"));
    let chat = cx
        .update(|cx| kagan.read(cx).chat_view())
        .expect("the chat on screen");
    cx.update_window(window, |_, window, cx| {
        chat.update(cx, |chat, cx| {
            chat.set_draft("Continue from fix the parser".into(), window, cx);
        });
    })
    .unwrap();
    cx.run_until_parked();
    open_handoff_menu(cx, window);
    select_handoff_provider(cx, window, "opencode");
    wait_until(cx, |cx| {
        shows(cx, window, "chat-option-row-opencode-default")
    });
    click(cx, window, "chat-option-row-opencode-default");
    wait_until(cx, |cx| {
        value_of(cx, window, "chat-model-chip").as_deref() == Some("OpenCode · Default")
    });
    assert_eq!(
        value_of(cx, window, "chat-prompt").as_deref(),
        Some("Continue from fix the parser"),
        "switching targets keeps what was typed"
    );
}

#[cfg(unix)]
#[gpui::test]
fn reopening_picker_in_handoff_checks_only_the_target(cx: &mut TestAppContext) {
    let (_kagan, window, _data, _id) = show_handoff_chat(cx, &["claude", "codex"], Vec::new());
    open_handoff_menu(cx, window);
    select_handoff_provider(cx, window, "codex");
    wait_until(cx, |cx| shows(cx, window, "chat-option-row-codex-default"));
    click(cx, window, "chat-option-row-codex-default");
    wait_until(cx, |cx| shows(cx, window, "chat-handoff-bar"));
    open_handoff_menu(cx, window);
    wait_until(cx, |cx| shows(cx, window, "chat-option-row-codex-default"));
    assert_eq!(
        selected_of(cx, window, "chat-option-row-codex-default"),
        Some(true),
        "the handoff target stays checked"
    );
    select_handoff_provider(cx, window, "claude");
    wait_until(cx, |cx| shows(cx, window, "chat-option-row-model-opus"));
    assert_eq!(
        selected_of(cx, window, "chat-option-row-model-opus"),
        Some(false),
        "the current provider is unchecked in handoff"
    );
}

#[cfg(unix)]
#[gpui::test]
fn handoff_submit_with_cached_non_default_model_forwards_option(cx: &mut TestAppContext) {
    let (_kagan, window, data, id) = show_handoff_chat(cx, &["claude", "opencode"], Vec::new());
    let bin = handoff_bin(data.path(), &["claude", "opencode"]);
    use_handoff_bin(cx, &bin);
    let seeded = seed_provider_thread(
        data.path(),
        "thr_opencode",
        "opencode",
        vec![model("coder", &[("coder", "Coder")])],
    );
    open_handoff_menu(cx, window);
    select_handoff_provider(cx, window, "opencode");
    wait_until(cx, |cx| shows(cx, window, "chat-option-row-opencode-coder"));
    click(cx, window, "chat-option-row-opencode-coder");
    wait_until(cx, |cx| shows(cx, window, "chat-handoff-bar"));
    assert_eq!(
        value_of(cx, window, "chat-model-chip").as_deref(),
        Some("OpenCode · Coder"),
        "the cached non-default model names the chip"
    );
    click(cx, window, "chat-handoff-submit");
    wait_until(cx, |cx| {
        cx.read(|cx| {
            Workspace::global(cx)
                .read(cx)
                .thread_records(cx)
                .iter()
                .any(|thread| {
                    thread.provider == "opencode" && thread.id != id && thread.id != seeded
                })
        })
    });
}

#[cfg(unix)]
#[gpui::test]
fn handoff_secondary_enter_matches_submit(cx: &mut TestAppContext) {
    let (kagan, window, _data, id) = show_handoff_chat(cx, &["claude", "opencode"], Vec::new());
    open_handoff_menu(cx, window);
    select_handoff_provider(cx, window, "opencode");
    wait_until(cx, |cx| {
        shows(cx, window, "chat-option-row-opencode-default")
    });
    click(cx, window, "chat-option-row-opencode-default");
    wait_until(cx, |cx| shows(cx, window, "chat-handoff-submit"));
    click(cx, window, "chat-prompt");
    wait_until(cx, |cx| focused_of(cx, window, "chat-prompt") == Some(true));
    let steer = if cfg!(target_os = "macos") {
        "cmd-enter"
    } else {
        "ctrl-enter"
    };
    cx.simulate_keystrokes(window, steer);
    wait_until(cx, |cx| {
        cx.read(|cx| {
            Workspace::global(cx)
                .read(cx)
                .thread_records(cx)
                .iter()
                .any(|thread| thread.provider == "opencode" && thread.id != id)
        })
    });
    let next = cx.read(|cx| {
        Workspace::global(cx)
            .read(cx)
            .thread_records(cx)
            .into_iter()
            .find(|thread| thread.provider == "opencode" && thread.id != id)
            .expect("the handoff thread")
            .id
    });
    wait_until(cx, |cx| {
        cx.read(|cx| kagan.read(cx).shown_thread(cx)) == Some(next.clone())
    });
    wait_until(cx, |cx| !shows(cx, window, "chat-handoff-bar"));
}

#[cfg(unix)]
#[gpui::test]
fn handoff_submit_succeeds_on_a_moved_thread(cx: &mut TestAppContext) {
    let (kagan, window, data, id) = show_handoff_chat(cx, &["claude", "opencode"], Vec::new());
    let other_dir = data.path().join("other-project");
    std::fs::create_dir_all(&other_dir).unwrap();
    let added = cx
        .foreground_executor()
        .block_test(cx.update(|cx| {
            Workspace::dispatch(
                Op::Project(kg_domain::ProjectOp::Add { path: other_dir }),
                cx,
            )
        }))
        .unwrap();
    let kg_domain::OpResult::Project(other_project) = added else {
        panic!("project");
    };
    cx.foreground_executor()
        .block_test(cx.update(|cx| {
            Workspace::dispatch(
                Op::Thread(ThreadOp::Move {
                    id: id.clone(),
                    project_id: other_project.id.clone(),
                }),
                cx,
            )
        }))
        .unwrap();
    cx.run_until_parked();

    open_handoff_menu(cx, window);
    select_handoff_provider(cx, window, "opencode");
    wait_until(cx, |cx| {
        shows(cx, window, "chat-option-row-opencode-default")
    });
    click(cx, window, "chat-option-row-opencode-default");
    wait_until(cx, |cx| shows(cx, window, "chat-handoff-submit"));
    click(cx, window, "chat-handoff-submit");
    wait_until(cx, |cx| {
        cx.read(|cx| {
            Workspace::global(cx)
                .read(cx)
                .thread_records(cx)
                .iter()
                .any(|thread| thread.provider == "opencode" && thread.id != id)
        })
    });
    let next = cx.read(|cx| {
        Workspace::global(cx)
            .read(cx)
            .thread_records(cx)
            .into_iter()
            .find(|thread| thread.provider == "opencode" && thread.id != id)
            .expect("the handoff thread")
    });
    assert_eq!(next.project_id, other_project.id);
    wait_until(cx, |cx| {
        cx.read(|cx| kagan.read(cx).shown_thread(cx)) == Some(next.id.clone())
    });
}

#[gpui::test]
fn paste_action_in_focused_prompt_attaches_local_file_and_keeps_plain_text(
    cx: &mut TestAppContext,
) {
    let (_kagan, window, data) = open(cx);
    let id = seed_thread(data.path(), Vec::new());
    kg_store::Store::open(data.path().join("kagan.sqlite3"))
        .unwrap()
        .set_thread_status(&id, ThreadStatus::Active, Timestamp(2))
        .unwrap();
    let file = data.path().join("pasted-note.txt");
    std::fs::write(&file, "hello").unwrap();

    reveal(cx, window, &id);
    wait_until(cx, |cx| shows(cx, window, "chat-prompt"));
    click(cx, window, "chat-prompt");
    cx.update(|cx| {
        cx.write_to_clipboard(ClipboardItem::new_string(
            file.to_string_lossy().into_owned(),
        ));
    });
    cx.dispatch_action(window, gpui_kit::component::input::Paste);
    cx.run_until_parked();
    assert!(
        shows(cx, window, "chat-attach-item-0"),
        "Paste action while chat-prompt is focused must attach the local file"
    );
    assert_eq!(
        value_of(cx, window, "chat-prompt").as_deref(),
        Some(""),
        "attached path must not also paste into the prompt text"
    );

    cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_string("plain text".into())));
    cx.dispatch_action(window, gpui_kit::component::input::Paste);
    cx.run_until_parked();
    assert_eq!(
        value_of(cx, window, "chat-prompt").as_deref(),
        Some("plain text"),
        "plain text must still fall through to InputState::paste"
    );
}

#[gpui::test]
fn reduce_motion_keeps_live_busy_labels_and_rows_static(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_running_chat(cx, Vec::new());
    cx.update(|cx| cx.set_reduce_motion(true));
    let at = now(cx);
    emit(
        cx,
        Event {
            thread_id: ThreadId("thr_chat".into()),
            seq: 1,
            at,
            kind: call_again("t1", "cargo t", ToolStatus::InProgress),
        },
    );
    wait_until(cx, |cx| shows(cx, window, "chat-work-1"));
    assert!(
        label(cx, window, "chat-work-1").contains("busy"),
        "the live work row keeps its accessible busy word"
    );
    #[cfg(unix)]
    assert!(
        crate::theme::working_seal_phase().is_none(),
        "reduce motion must leave the busy seal static"
    );
    emit(
        cx,
        Event {
            thread_id: ThreadId("thr_chat".into()),
            seq: 2,
            at,
            kind: EventKind::Thought {
                text: String::new(),
                message_id: None,
            },
        },
    );
    wait_until(cx, |cx| shows(cx, window, "chat-thought-2"));
    assert!(
        label(cx, window, "chat-thought-2").contains("Thinking…"),
        "the busy thought row keeps its static label"
    );
}

#[cfg(unix)]
#[gpui::test]
fn a_live_busy_row_animates_without_notifying_the_chat(cx: &mut TestAppContext) {
    let (kagan, window, _data) = show_running_chat(cx, Vec::new());
    let chat = cx
        .update(|cx| kagan.read(cx).chat_view())
        .expect("the chat on screen");
    let repaints = std::rc::Rc::new(std::cell::Cell::new(0usize));
    let seen = repaints.clone();
    let _watch = cx.update(|cx| {
        cx.observe(&chat, move |_, _| {
            seen.set(seen.get() + 1);
        })
    });
    let at = now(cx);
    emit(
        cx,
        Event {
            thread_id: ThreadId("thr_chat".into()),
            seq: 1,
            at,
            kind: call_again("t1", "cargo t", ToolStatus::InProgress),
        },
    );
    wait_until(cx, |cx| shows(cx, window, "chat-work-1"));
    cx.run_until_parked();
    assert!(
        crate::theme::working_seal_phase().is_some(),
        "the live busy row draws the shared working seal"
    );
    let before = repaints.get();
    cx.executor().advance_clock(Duration::from_millis(200));
    cx.run_until_parked();
    assert_eq!(
        repaints.get(),
        before,
        "animation frames notified the chat view"
    );
}

#[cfg(unix)]
fn start_standin_chat(
    cx: &mut TestAppContext,
) -> (
    Entity<crate::kagan::Kagan>,
    AnyWindowHandle,
    tempfile::TempDir,
    ThreadId,
) {
    use std::os::unix::fs::PermissionsExt as _;

    let (kagan, window, data) = open(cx);
    let bin = data.path().join("stop-bin");
    std::fs::create_dir_all(&bin).unwrap();
    let standin =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/acp-standin.py");
    std::fs::write(
        bin.join("opencode"),
        format!("#!/bin/sh\nexec python3 {} \"$@\"\n", standin.display()),
    )
    .unwrap();
    std::fs::set_permissions(bin.join("opencode"), std::fs::Permissions::from_mode(0o755)).unwrap();
    use_handoff_bin(cx, &bin);
    let run = Run {
        link: Link::Acp,
        project_id: kg_domain::ProjectId("prj_kagan".into()),
        program: "opencode".into(),
        title: Some("Stop chat".into()),
        environment: EnvironmentSpec::Personal,
        visibility: None,
        parent_thread_id: None,
        quiet: false,
        lifecycle_owner_thread_id: None,
        options: Vec::new(),
        prompt: Some("hold".into()),
        prompt_file: None,
        metadata: None,
    };
    let started = cx.update(|cx| Workspace::dispatch(Op::Thread(ThreadOp::Run(Box::new(run))), cx));
    let OpResult::Thread(thread) = cx.foreground_executor().block_test(started).unwrap() else {
        panic!("thread");
    };
    cx.run_until_parked();
    click(cx, window, &format!("thread-{}", thread.id.0));
    (kagan, window, data, thread.id)
}

#[cfg(unix)]
#[gpui::test]
fn the_prompt_cancel_keeps_the_agent_and_the_next_prompt_answers(cx: &mut TestAppContext) {
    let (kagan, window, _data, id) = start_standin_chat(cx);
    wait_until(cx, |cx| shows(cx, window, "chat-cancel"));
    assert!(!shows(cx, window, "chat-stop"));
    assert!(!shows(cx, window, "stop"), "the chat title bar has a Stop");
    assert_eq!(label(cx, window, "chat-cancel"), "Cancel");
    click(cx, window, "chat-cancel");
    wait_until(cx, |cx| {
        shows(cx, window, "chat-send") && !shows(cx, window, "chat-cancel")
    });
    assert!(
        thread_record(cx, &id).status.running(),
        "the agent stays running after the reply is cancelled"
    );
    assert!(!shows(cx, window, "chat-start-again"));
    let chat = cx.update(|cx| kagan.read(cx).chat_view()).expect("a chat");
    cx.update_window(window, |_, window, cx| {
        chat.update(cx, |chat, cx| chat.set_draft("copy".into(), window, cx));
    })
    .unwrap();
    wait_until(cx, |cx| disabled(cx, window, "chat-send") == Some(false));
    click(cx, window, "chat-send");
    wait_until(cx, |cx| {
        cx.update_window(window, |_, window, _| {
            crate::ui_registry::snapshots(window)
                .into_iter()
                .any(|element| {
                    element
                        .value
                        .as_deref()
                        .is_some_and(|value| value.contains("A line for the copy."))
                })
        })
        .unwrap()
    });
    assert!(
        thread_record(cx, &id).status.running(),
        "the next prompt ran on the same agent"
    );
    let stopped = cx.update(|cx| Workspace::dispatch(Op::Thread(ThreadOp::Stop { id }), cx));
    cx.foreground_executor().block_test(stopped).unwrap();
}

#[cfg(unix)]
#[gpui::test]
fn a_running_chat_stops_from_the_thread_menu(cx: &mut TestAppContext) {
    use gpui_kit::component::kbd::Kbd;

    let (_kagan, window, _data, id) = start_standin_chat(cx);
    wait_until(cx, |cx| shows(cx, window, "chat-cancel"));
    assert!(!shows(cx, window, "stop"), "the chat title bar has a Stop");
    click(cx, window, "thread-actions-trigger");
    wait_until(cx, |cx| shows(cx, window, "thread-stop"));
    assert_eq!(label(cx, window, "thread-stop"), "Stop agent");
    assert_eq!(
        role_of(cx, window, "thread-stop"),
        Some(gpui::Role::MenuItem)
    );
    let stop_key = Kbd::format(
        &kg_core::parse_chord(&chord("StopThread"), kg_domain::KeyPlatform::host()).unwrap(),
    );
    assert!(shows(cx, window, "thread-stop-key"));
    assert_eq!(
        value_of(cx, window, "thread-stop-key"),
        Some(stop_key),
        "Stop agent shows the key it answers to"
    );
    let stop_top = bounds_of(cx, window, "thread-stop").origin.y;
    let pin_top = bounds_of(cx, window, "thread-pin").origin.y;
    assert!(
        stop_top < pin_top,
        "Stop agent is the first row: {stop_top} against pin {pin_top}"
    );
    click(cx, window, "thread-stop");
    wait_until(cx, |cx| thread_record(cx, &id).status == ThreadStatus::Idle);
    wait_until(cx, |cx| shows(cx, window, "chat-start-again"));
    click(cx, window, "thread-actions-trigger");
    wait_until(cx, |cx| shows(cx, window, "popup-menu"));
    assert!(
        !shows(cx, window, "thread-stop"),
        "a stopped agent still offers Stop agent"
    );
}

fn frames_requested_by_a_draw(cx: &mut TestAppContext, window: AnyWindowHandle) -> usize {
    cx.update_window(window, |_, window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
        window.simulate_next_frame(cx)
    })
    .unwrap()
}

#[gpui::test]
fn an_idle_chat_with_an_unfinished_step_asks_for_no_more_frames(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat_with(
        cx,
        vec![
            EventKind::Message {
                role: Role::User,
                text: "run it".into(),
                message_id: None,
                attachments: Vec::new(),
            },
            EventKind::TurnStarted,
            tool(
                "t1",
                ToolKind::Execute,
                ToolStatus::InProgress,
                "cargo t",
                None,
                None,
            ),
            EventKind::TurnEnded {
                outcome: kg_domain::TurnOutcome::Interrupted,
                error: None,
            },
        ],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-turn-3"));
    click(cx, window, "chat-turn-3");
    wait_until(cx, |cx| shows(cx, window, "chat-work-3"));
    for _ in 0..3 {
        frames_requested_by_a_draw(cx, window);
        cx.run_until_parked();
    }
    assert_eq!(
        frames_requested_by_a_draw(cx, window),
        0,
        "an idle chat asked for another frame"
    );
}

#[gpui::test]
fn an_idle_chat_asks_for_no_more_frames(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat(cx);
    wait_until(cx, |cx| shows(cx, window, "chat-transcript"));
    for _ in 0..3 {
        frames_requested_by_a_draw(cx, window);
        cx.run_until_parked();
    }
    assert_eq!(
        frames_requested_by_a_draw(cx, window),
        0,
        "an idle chat asked for another frame"
    );
}

fn assert_idle(cx: &mut TestAppContext, window: AnyWindowHandle, what: &str) {
    for _ in 0..4 {
        frames_requested_by_a_draw(cx, window);
        cx.run_until_parked();
    }
    assert_eq!(
        frames_requested_by_a_draw(cx, window),
        0,
        "{what} asked for another frame"
    );
}

#[gpui::test]
fn a_failed_turn_with_an_unfinished_step_asks_for_no_more_frames(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat_with(
        cx,
        vec![
            EventKind::Message {
                role: Role::User,
                text: "run it".into(),
                message_id: None,
                attachments: Vec::new(),
            },
            EventKind::TurnStarted,
            tool(
                "t1",
                ToolKind::Execute,
                ToolStatus::InProgress,
                "cargo t",
                None,
                None,
            ),
            EventKind::TurnEnded {
                outcome: kg_domain::TurnOutcome::Failed,
                error: None,
            },
        ],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-work-3"));
    assert_idle(cx, window, "a failed turn with an unfinished step");
}

#[gpui::test]
fn an_open_turn_of_a_stopped_thread_asks_for_no_more_frames(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_chat_with(
        cx,
        vec![
            EventKind::Message {
                role: Role::User,
                text: "run it".into(),
                message_id: None,
                attachments: Vec::new(),
            },
            EventKind::TurnStarted,
            tool(
                "t1",
                ToolKind::Execute,
                ToolStatus::InProgress,
                "cargo t",
                None,
                None,
            ),
        ],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-turn-3"));
    click(cx, window, "chat-turn-3");
    wait_until(cx, |cx| shows(cx, window, "chat-work-3"));
    assert_idle(cx, window, "an open turn of a stopped thread");
}

#[gpui::test]
fn an_idle_child_card_asks_for_no_more_frames(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let parent = seed_thread(data.path(), Vec::new());
    let child = seed_child(
        data.path(),
        &parent,
        "thr_child_active",
        "An idle child",
        ThreadStatus::Active,
    );
    reveal(cx, window, &parent);
    wait_until(cx, |cx| shows(cx, window, "chat-card-children"));
    click(cx, window, "chat-card-children");
    wait_until(cx, |cx| {
        shows(cx, window, &format!("chat-card-child-{}", child.0))
    });
    assert_idle(cx, window, "an idle child card");
}

#[gpui::test]
fn a_busy_child_card_animates(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let parent = seed_thread(data.path(), Vec::new());
    let child = seed_child(
        data.path(),
        &parent,
        "thr_child_busy",
        "A busy child",
        ThreadStatus::Active,
    );
    reveal(cx, window, &parent);
    wait_until(cx, |cx| shows(cx, window, "chat-card-children"));
    click(cx, window, "chat-card-children");
    wait_until(cx, |cx| {
        shows(cx, window, &format!("chat-card-child-{}", child.0))
    });
    answering(&child, cx);
    cx.run_until_parked();
    for _ in 0..3 {
        frames_requested_by_a_draw(cx, window);
        cx.run_until_parked();
    }
    assert!(
        frames_requested_by_a_draw(cx, window) > 0,
        "a busy child card asked for no more frames"
    );
}

#[gpui::test]
fn an_active_idle_chat_with_an_open_turn_asks_for_no_more_frames(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_running_chat(
        cx,
        vec![
            EventKind::TurnStarted,
            tool(
                "t1",
                ToolKind::Execute,
                ToolStatus::InProgress,
                "cargo t",
                None,
                None,
            ),
        ],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-turn-2"));
    assert_eq!(
        label(cx, window, "chat-turn-2"),
        "Worked for 1 s · stopped",
        "an active but idle session has no turn still working"
    );
    assert_eq!(
        value_of(cx, window, "chat-turn-2").as_deref(),
        Some("collapsed · done"),
        "the open turn of an idle session carries no busy mark"
    );
    assert_idle(cx, window, "an active idle chat with an open turn");
}

#[gpui::test]
fn an_active_between_turns_chat_asks_for_no_more_frames(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = show_running_chat(
        cx,
        vec![
            EventKind::Message {
                role: Role::User,
                text: "run it".into(),
                message_id: None,
                attachments: Vec::new(),
            },
            EventKind::TurnStarted,
            tool(
                "t1",
                ToolKind::Execute,
                ToolStatus::InProgress,
                "cargo t",
                None,
                None,
            ),
            EventKind::TurnEnded {
                outcome: kg_domain::TurnOutcome::Interrupted,
                error: None,
            },
        ],
    );
    wait_until(cx, |cx| shows(cx, window, "chat-turn-3"));
    assert_idle(cx, window, "an active chat between turns");
}

#[gpui::test]
fn a_late_step_after_turn_end_does_not_restart_the_ticker(cx: &mut TestAppContext) {
    let (kagan, window, _data) = show_running_chat(cx, Vec::new());
    let at = now(cx);
    emit(
        cx,
        Event {
            thread_id: ThreadId("thr_chat".into()),
            seq: 1,
            at,
            kind: EventKind::TurnStarted,
        },
    );
    emit(
        cx,
        Event {
            thread_id: ThreadId("thr_chat".into()),
            seq: 2,
            at,
            kind: call_again("t1", "cargo t", ToolStatus::InProgress),
        },
    );
    emit(
        cx,
        Event {
            thread_id: ThreadId("thr_chat".into()),
            seq: 3,
            at,
            kind: EventKind::TurnEnded {
                outcome: kg_domain::TurnOutcome::Interrupted,
                error: None,
            },
        },
    );
    wait_until(cx, |cx| shows(cx, window, "chat-turn-2"));
    emit(
        cx,
        Event {
            thread_id: ThreadId("thr_chat".into()),
            seq: 4,
            at,
            kind: call_again("t1", "cargo t", ToolStatus::InProgress),
        },
    );
    cx.run_until_parked();
    assert_eq!(
        label(cx, window, "chat-turn-2"),
        "Worked for 1 s · stopped",
        "the late step does not revive the finished turn"
    );
    let chat = cx
        .update(|cx| kagan.read(cx).chat_view())
        .expect("the chat on screen");
    let repaints = std::rc::Rc::new(std::cell::Cell::new(0usize));
    let seen = repaints.clone();
    let _watch = cx.update(|cx| {
        cx.observe(&chat, move |_, _| {
            seen.set(seen.get() + 1);
        })
    });
    assert_idle(cx, window, "an active idle chat with a late step");
    let before = repaints.get();
    cx.executor().advance_clock(Duration::from_secs(2));
    cx.run_until_parked();
    assert_eq!(
        repaints.get(),
        before,
        "the late step restarted the one second ticker"
    );
}
