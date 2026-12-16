use super::chord;
use kg_core::Workspace;
use std::path::Path;
#[cfg(unix)]
use std::time::Duration;

use gpui_kit::{AnyWindowHandle, AppContext as _, TestAppContext};
use kg_domain::{InteractionOption, Op, OpResult, Plugin, PluginId, PluginOp, ThreadOp};

#[cfg(unix)]
use super::run_program;
use super::{
    click, click_within, focused_of, label, open, pending, press_key, run_op, run_shell,
    show_panels, shows, value_of, wait_until, wait_until_reporting,
};

#[cfg(unix)]
#[gpui_kit::test]
fn a_thread_marks_busy_then_done_then_idle_once_read(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt;
    let (_kagan, window, _data) = open(cx);
    let folder = tempfile::tempdir().unwrap();
    let program = folder.path().join("agent");
    std::fs::write(
        &program,
        "#!/bin/sh\nprintf '\\033]2;\\342\\227\\220 work\\007'; sleep 8; printf '\\033]2;\\342\\234\\263 work\\007'; sleep 30\n",
    )
    .unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let thread = run_program(cx, &program.display().to_string());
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

#[gpui_kit::test]
fn one_and_two_pick_an_answer_in_the_ask_card(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    show_panels(cx, window);
    let asking = cx.update(|cx| {
        Workspace::dispatch(
            Op::Thread(ThreadOp::Ask {
                id: id.clone(),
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
            crate::ui_registry::find(window, &gpui_kit::ElementId::Name(row.into()))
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

#[gpui_kit::test]
fn a_pending_question_stays_needs_you_after_the_thread_is_opened(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    let other = run_shell(cx);
    let row = format!("thread-{}", id.0);
    let mark = format!("thread-mark-{}", id.0);
    wait_until(cx, |cx| shows(cx, window, &row));
    let asking = cx.update(|cx| {
        Workspace::dispatch(
            Op::Thread(ThreadOp::Ask {
                id: id.clone(),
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

#[gpui_kit::test]
fn a_dismissed_question_stops_needing_you(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    let row = format!("thread-{}", id.0);
    let mark = format!("thread-mark-{}", id.0);
    wait_until(cx, |cx| shows(cx, window, &row));
    let asking = cx.update(|cx| {
        Workspace::dispatch(
            Op::Thread(ThreadOp::Ask {
                id: id.clone(),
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

#[gpui_kit::test]
fn a_synthetic_dismiss_leaves_the_question_open(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    let mark = format!("thread-mark-{}", id.0);
    wait_until(cx, |cx| shows(cx, window, &format!("thread-{}", id.0)));
    let _asking = cx.update(|cx| {
        Workspace::dispatch(
            Op::Thread(ThreadOp::Ask {
                id: id.clone(),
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
    wait_for_mark(cx, window, &mark, "needs you");
    let question = pending(cx, &id).into_iter().next().expect("question");
    let cancel = format!("ask-cancel-{}", question.id.0);
    {
        let _armed = crate::synthetic::arm();
        click(cx, window, &cancel);
        assert!(crate::synthetic::take_person_blocked());
    }
    crate::synthetic::with_active(|| click(cx, window, &cancel));
    assert!(crate::synthetic::take_person_blocked());
    assert_eq!(pending(cx, &id).len(), 1);
    click(cx, window, &cancel);
    wait_until(cx, |cx| pending(cx, &id).is_empty());
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_shown_thread_that_goes_idle_is_never_needs_you(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt;
    let (_kagan, window, _data) = open(cx);
    let folder = tempfile::tempdir().unwrap();
    let program = folder.path().join("agent");
    std::fs::write(
        &program,
        "#!/bin/sh\nprintf '\\033]2;\\342\\227\\220 work\\007'; sleep 8; printf '\\033]2;\\342\\234\\263 work\\007'; sleep 30\n",
    )
    .unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let thread = run_program(cx, &program.display().to_string());
    let mark = format!("thread-mark-{}", thread.0);
    click(cx, window, &format!("thread-{}", thread.0));
    let mut seen = wait_for_mark(cx, window, &mark, "busy");
    seen.extend(wait_for_mark(cx, window, &mark, "idle"));
    assert!(
        !seen.iter().any(|word| word == "needs you"),
        "a shown thread went idle without needing the person: {seen:?}"
    );
}

// A rebuilt row keeps turning: the working seal draws the angle the window's clock is at, so a row
// built again in the middle of a turn joins that turn instead of starting again at the top.
#[cfg(unix)]
#[gpui_kit::test]
fn a_rebuilt_working_seal_keeps_its_phase(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt;
    let (_kagan, window, _data) = open(cx);
    let folder = tempfile::tempdir().unwrap();
    let program = folder.path().join("agent");
    std::fs::write(
        &program,
        "#!/bin/sh\nprintf '\\033]2;\\342\\227\\220 work\\007'; sleep 30\n",
    )
    .unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let thread = run_program(cx, &program.display().to_string());
    let mark = format!("thread-mark-{}", thread.0);
    wait_for_mark(cx, window, &mark, "busy");
    let row = format!("thread-{}", thread.0);
    let turn = |cx: &mut TestAppContext| {
        click(cx, window, &row);
        crate::theme::working_seal_phase()
            .expect("the working row drew a seal that reports no angle")
    };
    let first = turn(cx);
    cx.executor().advance_clock(Duration::from_millis(200));
    let second = turn(cx);
    assert_ne!(
        first, second,
        "a busy row rebuilt 200 ms into its turn drew the turn's first angle again, so the mark \
         starts its own clock on every rebuild and stands still while the row is drawn again"
    );
    cx.executor().advance_clock(Duration::from_millis(200));
    let third = turn(cx);
    assert_ne!(
        second, third,
        "two busy rows rebuilt 200 ms apart drew the same angle, so the mark is not turning on the \
         window's clock"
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

/// A plugin with a key command that opens another thread and a panel, and a probe command that
/// asks for a panel that does not exist and logs the answer it gets back.
pub(in crate::tests) const NAVIGATOR_SOURCE: &str = r#"import { View, div } from "gpui-kit";
import { fail, next, reply } from "kagan/jobs";
import { log, openPanel, openThread } from "kagan/host";
import { list } from "kagan/threads";
export default class Plugin extends View {
  init(_props, cx) {
    cx.spawn(async () => {
      for (;;) {
        const job = await next();
        handle(job).then(
          (value) => reply(job.id, value),
          (error) => fail(job.id, String(error)),
        );
      }
    });
  }
  render() { return ""; }
}
export class NotesPanel extends View {
  render() { return div().child("Notes"); }
}
async function handle(job) {
  if (job.kind !== "command") throw new Error(`Unknown job ${job.kind}`);
  if (job.command === "show") {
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
}
"#;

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
    std::fs::write(root.join("main.js"), NAVIGATOR_SOURCE).unwrap();
    std::fs::create_dir_all(root.join("ui")).unwrap();
    std::fs::write(root.join("ui/notes.html"), "<p>Notes</p>").unwrap();
    let store = kg_store::Store::open(data.join("kagan.sqlite3")).unwrap();
    store
        .insert_plugin(&Plugin {
            id: PluginId("dev.kagan.navigator".into()),
            source: root.display().to_string(),
            root: dunce::canonicalize(root).unwrap(),
            commit: None,
            enabled: true,
            approved: serde_json::json!({
                "powers": { "areas": ["threads"] }, "downloads": {}, "folders": {}
            }),
            skills: Vec::new(),
            error: None,
            state: None,
        })
        .unwrap();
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
