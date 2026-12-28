use super::chord;
use std::path::Path;
#[cfg(unix)]
use std::time::Duration;

use gpui::{AnyWindowHandle, AppContext as _, TestAppContext};
use kg_domain::{Op, OpError, OpResult, PluginId, PluginOp, UI_PERSON_ONLY, UiOp};

use super::{
    click, click_within, focused_of, label, open, pending, press_key, run_op, run_shell,
    show_panels, shows, ui, value_of, wait_until, wait_until_reporting,
};
#[cfg(unix)]
use super::{frames_requested_by_a_draw, run_program};
use crate::tests::plugin::{command_plugin_source, insert_plugin, plugin};

#[cfg(unix)]
fn working_agent(cx: &mut TestAppContext) -> (kg_domain::ThreadId, tempfile::TempDir) {
    use std::os::unix::fs::PermissionsExt;
    let folder = tempfile::tempdir().unwrap();
    let program = folder.path().join("agent");
    std::fs::write(
        &program,
        "#!/bin/sh\nprintf '\\033]2;\\342\\227\\220 work\\007'; sleep 8; printf '\\033]2;\\342\\234\\263 work\\007'; sleep 30\n",
    )
    .unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let thread = run_program(cx, &program.display().to_string());
    (thread, folder)
}

#[cfg(unix)]
#[gpui::test]
fn a_thread_marks_busy_then_done_then_idle_once_read(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let (thread, _agent) = working_agent(cx);
    let other = run_shell(cx);
    let mark = format!("thread-mark-{}", thread.0);
    click(cx, window, &format!("thread-{}", thread.0));
    wait_for_mark(cx, window, &mark, "busy");
    click(cx, window, &format!("thread-{}", other.0));
    show_panels(cx, window);
    wait_for_mark(cx, window, &mark, "done");
    // R9: the turn finished while another thread was on screen, so its seal keeps a small done
    // mark until the person opens it.
    assert!(
        shows(cx, window, &format!("thread-done-{}", thread.0)),
        "a finished turn on an unopened thread drew no done mark"
    );
    let asking = crate::tests::kagan::ask_yes_no(cx, &thread, "Keep going?");
    wait_for_mark(cx, window, &mark, "needs you");
    click(cx, window, &format!("thread-{}", thread.0));
    show_panels(cx, window);
    wait_for_mark(cx, window, &mark, "needs you");
    let question = pending(cx, &thread).into_iter().next().expect("question");
    click_within(
        cx,
        window,
        &format!("ask-option-{}-yes", question.id.0),
        &format!("ask-card-{}", question.id.0),
    );
    cx.run_until_parked();
    click(cx, window, &format!("ask-submit-{}", question.id.0));
    cx.foreground_executor().block_test(asking).unwrap();
    wait_for_mark(cx, window, &mark, "idle");
    assert!(
        !shows(cx, window, &format!("thread-done-{}", thread.0)),
        "opening the thread kept its done mark"
    );
}

#[gpui::test]
fn one_and_two_pick_an_answer_in_the_ask_card(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    show_panels(cx, window);
    let asking = crate::tests::kagan::ask_yes_no(cx, &id, "Keep going?");
    wait_until(cx, |cx| !pending(cx, &id).is_empty());
    let question = pending(cx, &id).into_iter().next().expect("question");
    let card = format!("ask-card-{}", question.id.0);
    wait_until(cx, |cx| shows(cx, window, &card));
    // The card sits in Questions: F6 reaches the panel's tab and Tab walks to the card.
    press_key(cx, window, "f6");
    cx.run_until_parked();
    for _ in 0..30 {
        if focused_of(cx, window, &format!("ask-card-{}", question.id.0)) == Some(true) {
            break;
        }
        press_key(cx, window, "tab");
        cx.run_until_parked();
    }
    let picked = |cx: &mut TestAppContext, option: &str| {
        let row = format!("ask-option-{}-{option}", question.id.0);
        cx.update_window(window, |_, window, _| {
            crate::ui_registry::find(window, &gpui::ElementId::Name(row.into()))
                .and_then(|element| element.selected)
        })
        .unwrap()
    };
    press_key(cx, window, "2");
    cx.run_until_parked();
    assert_eq!(picked(cx, "no"), Some(true), "2 picks No");
    press_key(cx, window, "1");
    cx.run_until_parked();
    assert_eq!(picked(cx, "yes"), Some(true), "1 picks Yes");
    press_key(cx, window, "enter");
    cx.foreground_executor().block_test(asking).unwrap();
    wait_until(cx, |cx| !shows(cx, window, &card));
}

#[gpui::test]
fn a_pending_question_stays_needs_you_after_the_thread_is_opened(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    let other = run_shell(cx);
    let row = format!("thread-{}", id.0);
    let mark = format!("thread-mark-{}", id.0);
    wait_until(cx, |cx| shows(cx, window, &row));
    let asking = crate::tests::kagan::ask_yes_no(cx, &id, "Keep going?");
    wait_for_mark(cx, window, &mark, "needs you");
    click(cx, window, &row);
    click(cx, window, &format!("thread-{}", other.0));
    assert_eq!(label(cx, window, &mark), "needs you");
    assert_eq!(value_of(cx, window, &row).as_deref(), Some("needs you"));
    let question = pending(cx, &id).into_iter().next().expect("question");
    click(cx, window, &row);
    show_panels(cx, window);
    click_within(
        cx,
        window,
        &format!("ask-option-{}-yes", question.id.0),
        &format!("ask-card-{}", question.id.0),
    );
    cx.run_until_parked();
    click(cx, window, &format!("ask-submit-{}", question.id.0));
    cx.foreground_executor().block_test(asking).unwrap();
    wait_for_mark(cx, window, &mark, "idle");
}

#[gpui::test]
fn a_dismissed_question_stops_needing_you(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    let row = format!("thread-{}", id.0);
    let mark = format!("thread-mark-{}", id.0);
    wait_until(cx, |cx| shows(cx, window, &row));
    let asking = crate::tests::kagan::ask_yes_no(cx, &id, "Keep going?");
    wait_for_mark(cx, window, &mark, "needs you");
    let question = pending(cx, &id).into_iter().next().expect("question");
    click(cx, window, &format!("ask-cancel-{}", question.id.0));
    cx.foreground_executor().block_test(asking).unwrap();
    wait_for_mark(cx, window, &mark, "idle");
    assert!(
        pending(cx, &id).is_empty(),
        "a dismissed question leaves nothing open"
    );
}

#[gpui::test]
fn a_synthetic_dismiss_leaves_the_question_open(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    let mark = format!("thread-mark-{}", id.0);
    wait_until(cx, |cx| shows(cx, window, &format!("thread-{}", id.0)));
    let _asking = crate::tests::kagan::ask_yes_no(cx, &id, "Keep going?");
    wait_for_mark(cx, window, &mark, "needs you");
    let question = pending(cx, &id).into_iter().next().expect("question");
    let cancel = format!("ask-cancel-{}", question.id.0);
    let clicked = ui(
        cx,
        UiOp::Click {
            element_id: cancel.clone(),
            within: None,
            window: 0,
        },
    );
    assert!(matches!(clicked, Err(OpError::Invalid(ref message)) if message == UI_PERSON_ONLY));
    assert_eq!(pending(cx, &id).len(), 1);
    click(cx, window, &cancel);
    wait_until(cx, |cx| pending(cx, &id).is_empty());
}

#[cfg(unix)]
#[gpui::test]
fn a_shown_thread_that_goes_idle_is_never_needs_you(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let (thread, _agent) = working_agent(cx);
    let mark = format!("thread-mark-{}", thread.0);
    click(cx, window, &format!("thread-{}", thread.0));
    let mut seen = wait_for_mark(cx, window, &mark, "busy");
    seen.extend(wait_for_mark(cx, window, &mark, "idle"));
    assert!(
        !seen.iter().any(|word| word == "needs you"),
        "a shown thread went idle without needing the person: {seen:?}"
    );
}

#[cfg(unix)]
#[gpui::test]
fn an_idle_thread_stops_the_spinner_clock(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let (thread, _agent) = working_agent(cx);
    let mark = format!("thread-mark-{}", thread.0);
    wait_for_mark(cx, window, &mark, "busy");
    let _ = run_op(
        cx,
        Op::Thread(kg_domain::ThreadOp::Stop { id: thread.clone() }),
    );
    wait_for_mark(cx, window, &mark, "ended");
    cx.run_until_parked();
    let before = crate::theme::turning_marks();
    for _ in 0..10 {
        cx.executor().advance_clock(Duration::from_millis(50));
        cx.run_until_parked();
    }
    assert_eq!(
        crate::theme::turning_marks(),
        before,
        "a stopped spinner kept the animation clock running"
    );
}

// A thread can compile for an hour, so its seal turns in bounded steps and never on every frame.
#[cfg(unix)]
#[gpui::test]
fn a_working_row_keeps_turning_at_a_bounded_rate(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let (thread, _agent) = working_agent(cx);
    wait_for_mark(cx, window, &format!("thread-mark-{}", thread.0), "busy");
    for _ in 0..4 {
        frames_requested_by_a_draw(cx, window);
        cx.run_until_parked();
    }
    assert_eq!(
        frames_requested_by_a_draw(cx, window),
        0,
        "a working row asked the window to draw again on the next frame"
    );
    let before = crate::theme::turning_marks();
    for _ in 0..100 {
        cx.executor().advance_clock(Duration::from_millis(10));
        cx.run_until_parked();
    }
    let turns = crate::theme::turning_marks() - before;
    assert!(
        (10..=25).contains(&turns),
        "a working row moved its seal {turns} times in one second"
    );
}

#[track_caller]
pub(in crate::tests) fn wait_for_mark(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    name: &str,
    word: &str,
) -> Vec<String> {
    let seen = std::cell::RefCell::new(Vec::new());
    wait_until_reporting(
        cx,
        |cx| {
            let text = label(cx, window, name);
            let mut seen = seen.borrow_mut();
            if seen.last() != Some(&text) {
                seen.push(text.clone());
            }
            text == word
        },
        |_| format!("{name} never read {word:?}; saw {:?}", seen.borrow()),
    );
    seen.into_inner()
}

pub(in crate::tests) fn install_navigator(data: &Path) {
    let root = data.join("plugins").join("navigator");
    std::fs::create_dir_all(&root).unwrap();
    let manifest = serde_json::json!({
        "id": "dev.kagan.navigator",
        "name": "Navigator",
        "version": "1.0.0",
        "kagan": ">=0.27.0",
        "entry": "main.js",
        "instructions": "Opens threads and panels.",
        "powers": { "areas": ["threads"] },
        "commands": [
            { "id": "show", "title": "Show", "key": "secondary-alt-y", "when": "thread" },
            { "id": "probe", "title": "Probe", "when": "always" },
            { "id": "panel", "title": "Panel", "when": "always" },
            { "id": "project", "title": "Project", "key": "secondary-alt-t", "when": "project" },
            { "id": "clash", "title": "Clash", "key": chord("NewThread"), "when": "always" },
            { "id": "chord", "title": "Chord", "key": format!("{} x", chord("NewThread")), "when": "always" },
            { "id": "prefixed", "title": "Prefixed", "key": "secondary-alt-z z", "when": "always" }
        ],
        "ui": { "panels": [
            { "id": "notes", "title": "Notes", "web": "ui/notes.html", "placement": "left" }
        ] }
    });
    std::fs::write(root.join("kagan.json"), manifest.to_string()).unwrap();
    let source = command_plugin_source(
        "import { log, openPanel, openThread } from \"kagan/host\";\nimport { list } from \"kagan/threads\";\n",
        "",
        r#"  if (job.command === "show") {
    const other = (await list({ limit: 20 })).find((thread) => thread.id !== job.threadId);
    if (!other) throw new Error("no other thread");
    await openThread(other.id);
    await openPanel("notes", { from: job.threadId });
    log("info", "show ran");
    return null;
  }
  if (job.command === "panel") {
    try {
      await openPanel("notes", {});
      log("info", "panel ran");
    } catch (error) {
      log("info", `panel refused: ${String(error)}`);
    }
    return null;
  }
  if (job.command === "project") {
    log("info", "project ran");
    return null;
  }
  if (job.command === "clash") {
    log("info", "clash ran");
    return null;
  }
  if (job.command === "chord") {
    log("info", "chord ran");
    return null;
  }
  if (job.command === "prefixed") {
    log("info", "prefixed ran");
    return null;
  }
  if (job.command === "probe") {
    try {
      await openPanel("missing", {});
      log("info", "probe opened");
    } catch (error) {
      log("info", `probe refused: ${String(error)}`);
    }
    return null;
  }
  throw new Error(`Unknown command ${job.command}`);
"#,
    );
    std::fs::write(root.join("main.js"), source).unwrap();
    std::fs::create_dir_all(root.join("ui")).unwrap();
    std::fs::write(root.join("ui/notes.html"), "<p>Notes</p>").unwrap();
    insert_plugin(
        data,
        &plugin(
            "dev.kagan.navigator",
            dunce::canonicalize(root).unwrap(),
            serde_json::json!({
                "powers": { "areas": ["threads"] }, "downloads": {}, "folders": {}
            }),
        ),
    );
}

/// The plugin's log, as its own output reports it.
pub(in crate::tests) fn plugin_log(cx: &mut TestAppContext, id: &str) -> String {
    let logs = run_op(
        cx,
        Op::Plugin(PluginOp::Logs {
            id: PluginId(id.into()),
            follow: false,
            after: None,
        }),
    );
    match logs {
        OpResult::Logs { text, .. } => text,
        other => panic!("{other:?}"),
    }
}
