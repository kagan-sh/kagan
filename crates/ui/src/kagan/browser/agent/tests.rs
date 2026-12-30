#![expect(
    clippy::disallowed_methods,
    reason = "temporary W0-B allowlist: UI filesystem and process call sites are cleaned up in W5"
)]
use super::{Agent, reuses_existing_page};
use crate::kagan::Kagan;
use crate::kagan::browser::act::EVAL_ASYNC;
use crate::kagan::browser::address::page_url;
use crate::kagan::browser::agent::session::idle;
use crate::kagan::browser::page::BrowserPage;
use crate::kagan::browser::state::ThreadBrowser;
use crate::tests::kagan::with_sh;
use crate::web_page::WebPage;
use gpui::{AnyWindowHandle, AppContext as _, Entity, TestAppContext};
use kg_core::Workspace;
use kg_domain::{BrowserConsoleEntry, BrowserOp, Op, OpError, OpResult, ThreadId, ThreadOp};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

const IDLE_ENDED: &str = "the browser session ended after 30 idle minutes";
const NO_SESSION: &str = "no browser session; run kg browser open <url> first";
const ENDED: &str = "the browser session ended";

type FakePageEval = dyn FnMut(&str, Duration) -> Result<String, OpError>;

const NOT_READY: &str = r#"{"ok":true,"url":"https://example.test/","title":"","ready":false}"#;
const READY: &str = r#"{"ok":true,"url":"https://example.test/","title":"","ready":true}"#;

thread_local! {
    static FAKE_PAGE_CAPTURES: RefCell<HashMap<ThreadId, kg_webview::Image>> =
        RefCell::new(HashMap::new());
    static FAKE_PAGE_EVALS: RefCell<HashMap<ThreadId, Box<FakePageEval>>> =
        RefCell::new(HashMap::new());
}

fn fake_page_eval(
    thread: &ThreadId,
    respond: impl FnMut(&str, Duration) -> Result<String, OpError> + 'static,
) {
    FAKE_PAGE_EVALS.with(|evals| {
        evals.borrow_mut().insert(thread.clone(), Box::new(respond));
    });
}

pub(super) fn run_fake_page_eval(
    thread: &ThreadId,
    script: &str,
    wait: Duration,
) -> Option<Result<String, OpError>> {
    FAKE_PAGE_EVALS.with(|evals| {
        evals
            .borrow_mut()
            .get_mut(thread)
            .map(|respond| respond(script, wait))
    })
}

fn fake_page_capture(thread: &ThreadId, image: kg_webview::Image) {
    FAKE_PAGE_CAPTURES.with(|captures| {
        captures.borrow_mut().insert(thread.clone(), image);
    });
}

pub(super) fn take_fake_page_capture(thread: &ThreadId) -> Option<kg_webview::Image> {
    FAKE_PAGE_CAPTURES.with(|captures| captures.borrow().get(thread).cloned())
}

fn thread(name: &str) -> ThreadId {
    ThreadId(name.to_owned())
}

/// An open window and one thread the sidebar knows, for the drive tests.
fn harness(cx: &mut TestAppContext) -> (Entity<Kagan>, AnyWindowHandle, ThreadId) {
    let (kagan, window, _data) = crate::tests::kagan::open(cx);
    with_sh(cx);
    let owner = crate::tests::kagan::seed_idle_thread(cx);
    (kagan, window, owner)
}

fn stale(now: Instant) -> Instant {
    now.checked_sub(Duration::from_mins(31))
        .expect("the test clock is past the epoch plus 31 minutes")
}

fn dispatch(cx: &mut TestAppContext, op: BrowserOp) -> Result<OpResult, OpError> {
    let task = cx.update(|cx| Workspace::dispatch(Op::Browser(op), cx));
    cx.foreground_executor().block_test(task)
}

fn fake_page_session(cx: &mut TestAppContext, kagan: &Entity<Kagan>, id: &ThreadId) {
    cx.update(|cx| {
        kagan.update(cx, |kagan, cx| {
            kagan.drive_browser_for_test(id.clone(), "https://example.test/");
            let page = cx.new(|_| WebPage::fake());
            kagan
                .browser
                .session_mut(id)
                .tabs
                .active_mut()
                .page
                .open(page);
        });
    });
}

fn spawn_dispatch(
    cx: &mut TestAppContext,
    op: BrowserOp,
) -> async_channel::Receiver<Result<OpResult, OpError>> {
    let task = cx.update(|cx| Workspace::dispatch(Op::Browser(op), cx));
    let (sender, receiver) = async_channel::bounded(1);
    cx.foreground_executor()
        .spawn(async move {
            let _ = sender.send(task.await).await;
        })
        .detach();
    receiver
}

fn dispatch_timed(cx: &mut TestAppContext, op: BrowserOp) -> Result<OpResult, OpError> {
    let receiver = spawn_dispatch(cx, op);
    let mut answer = None;
    crate::tests::kagan::wait_until(cx, |_| {
        answer = receiver.try_recv().ok();
        answer.is_some()
    });
    answer.expect("the browser call answered")
}

fn tabs(cx: &mut TestAppContext, thread_id: &ThreadId) -> Vec<kg_domain::BrowserTabView> {
    let Ok(OpResult::BrowserTabs(tabs)) = dispatch(
        cx,
        BrowserOp::Tabs {
            thread_id: thread_id.clone(),
        },
    ) else {
        panic!("browser tabs");
    };
    tabs
}

#[test]
fn thirty_idle_minutes_end_the_drive() {
    let used = Instant::now();
    assert!(!idle(used, used + Duration::from_mins(29)));
    assert!(idle(used, used + Duration::from_mins(31)));
}

#[test]
fn a_native_page_is_kept_only_when_handing_it_to_an_agent() {
    assert!(reuses_existing_page(true, true));
    assert!(!reuses_existing_page(true, false));
    assert!(!reuses_existing_page(false, true));
    assert!(!reuses_existing_page(false, false));
}

#[gpui::test]
fn an_idle_drive_ends_before_the_next_command(cx: &mut TestAppContext) {
    let (kagan, window, owner) = harness(cx);
    let now = Instant::now();
    for begin in [false, true] {
        let result = cx
            .update_window(window, |_, window, cx| {
                kagan.update(cx, |kagan, cx| {
                    let session = kagan.browser.session_mut(&owner);
                    session.agent = Some(Agent {
                        thread: owner.clone(),
                        url: "https://example.com/".into(),
                        used: stale(now),
                    });
                    session.tabs.active_mut().page = BrowserPage::Closed;
                    if begin {
                        kagan
                            .begin_open(
                                &owner,
                                None,
                                &page_url("example.com").expect("a URL"),
                                now,
                                window,
                                cx,
                            )
                            .map(|_| ())
                    } else {
                        kagan.require(&owner, None, now, window, cx).map(|_| ())
                    }
                })
            })
            .expect("a window");
        assert_eq!(
            result,
            Err(OpError::NotFound(IDLE_ENDED.into())),
            "begin={begin}"
        );
        assert!(
            cx.update(|cx| kagan
                .read(cx)
                .browser
                .sessions
                .get(&owner)
                .is_some_and(|session| session.agent.is_none())),
            "the drive ended, begin={begin}"
        );
    }
}

#[gpui::test]
fn two_threads_drive_independent_tabs_and_close(cx: &mut TestAppContext) {
    let (kagan, _window, owner) = harness(cx);
    let other = thread("thr_other");
    cx.update(|cx| {
        kagan.update(cx, |kagan, _| {
            kagan.drive_browser_for_test(owner.clone(), "https://owner.test/");
            kagan.drive_browser_for_test(other.clone(), "https://other.test/");
        });
    });
    for _ in 0..2 {
        assert_eq!(
            dispatch(
                cx,
                BrowserOp::TabNew {
                    url: None,
                    thread_id: owner.clone()
                }
            ),
            Ok(OpResult::Done)
        );
    }
    assert_eq!(
        dispatch(
            cx,
            BrowserOp::TabNew {
                url: None,
                thread_id: other.clone()
            }
        ),
        Ok(OpResult::Done)
    );
    assert_eq!(tabs(cx, &owner).len(), 3);
    assert_eq!(tabs(cx, &other).len(), 2);

    assert_eq!(
        dispatch(
            cx,
            BrowserOp::Close {
                thread_id: owner.clone()
            }
        ),
        Ok(OpResult::Done)
    );
    let drivers = cx.update(|cx| {
        let kagan = kagan.read(cx);
        (
            kagan.browser_driver_for_thread_for_test(&owner),
            kagan.browser_driver_for_thread_for_test(&other),
        )
    });
    assert_eq!(drivers, (None, Some(other.clone())));
    let preserved = cx.update(|cx| {
        let kagan = kagan.read(cx);
        (
            kagan.browser_tabs_for_thread_for_test(&owner).len(),
            kagan.browser_tabs_for_thread_for_test(&other).len(),
        )
    });
    assert_eq!(preserved, (3, 2));
    assert_eq!(
        dispatch(
            cx,
            BrowserOp::Close {
                thread_id: other.clone()
            }
        ),
        Ok(OpResult::Done)
    );
    assert!(cx.update(|cx| {
        kagan
            .read(cx)
            .browser_driver_for_thread_for_test(&other)
            .is_none()
    }));
}

#[gpui::test]
fn another_threads_open_and_snapshot_do_not_conflict_with_a_drive(cx: &mut TestAppContext) {
    let (kagan, _window, owner) = harness(cx);
    let other = thread("thr_other");
    cx.update(|cx| {
        kagan.update(cx, |kagan, _| {
            kagan.drive_browser_for_test(owner.clone(), "https://owner.test/");
        });
    });
    assert_eq!(
        dispatch(
            cx,
            BrowserOp::Status {
                tab: None,
                thread_id: other.clone()
            }
        ),
        Err(OpError::NotFound(NO_SESSION.into()))
    );
    let opened = dispatch(
        cx,
        BrowserOp::Open {
            url: "https://other.test/".into(),
            tab: None,
            thread_id: other.clone(),
        },
    );
    assert!(
        !matches!(opened, Err(OpError::Invalid(_))),
        "another thread's drive must not refuse this open: {opened:?}"
    );
    cx.update(|cx| {
        kagan.update(cx, |kagan, _| {
            kagan.drive_browser_for_test(other.clone(), "https://other.test/");
        });
    });
    for id in [&owner, &other] {
        assert_eq!(
            dispatch(
                cx,
                BrowserOp::Snapshot {
                    diff: false,
                    tab: None,
                    thread_id: id.clone()
                }
            ),
            Err(OpError::NotFound(ENDED.into()))
        );
    }
    let drivers = cx.update(|cx| {
        let kagan = kagan.read(cx);
        (
            kagan.browser_driver_for_thread_for_test(&owner),
            kagan.browser_driver_for_thread_for_test(&other),
        )
    });
    assert_eq!(drivers, (Some(owner.clone()), Some(other)));
}

#[gpui::test]
fn hover_wait_console_and_eval_require_the_driven_page(cx: &mut TestAppContext) {
    let (kagan, _window, owner) = harness(cx);
    cx.update(|cx| {
        kagan.update(cx, |kagan, _| {
            kagan.drive_browser_for_test(owner.clone(), "https://example.test/");
        });
    });
    let ops = [
        BrowserOp::Hover {
            ref_id: 1,
            tab: None,
            thread_id: owner.clone(),
        },
        BrowserOp::Wait {
            text: Some("Ready".into()),
            selector: None,
            timeout_ms: 10_000,
            tab: None,
            thread_id: owner.clone(),
        },
        BrowserOp::Console {
            clear: false,
            tab: None,
            thread_id: owner.clone(),
        },
        BrowserOp::Eval {
            js: "1 + 1".into(),
            tab: None,
            thread_id: owner.clone(),
        },
    ];
    for op in ops {
        assert_eq!(
            dispatch(cx, op.clone()),
            Err(OpError::NotFound(ENDED.into())),
            "{op:?}"
        );
    }
    let other = thread("thr_other");
    for op in [
        BrowserOp::Wait {
            text: None,
            selector: None,
            timeout_ms: 10_000,
            tab: None,
            thread_id: other.clone(),
        },
        BrowserOp::Console {
            clear: true,
            tab: None,
            thread_id: other.clone(),
        },
        BrowserOp::Eval {
            js: "1".into(),
            tab: None,
            thread_id: other,
        },
    ] {
        assert_eq!(
            dispatch(cx, op.clone()),
            Err(OpError::NotFound(NO_SESSION.into())),
            "{op:?}"
        );
    }
}

#[test]
fn wait_timeout_defaults_to_ten_seconds_and_caps_at_thirty() {
    assert_eq!(
        super::script::bounded_timeout(10_000),
        Duration::from_secs(10)
    );
    assert_eq!(
        super::script::bounded_timeout(60_000),
        Duration::from_secs(30)
    );
    assert_eq!(
        super::script::bounded_timeout(250),
        Duration::from_millis(250)
    );
}

fn wait_op(thread_id: &ThreadId, timeout_ms: u64) -> BrowserOp {
    BrowserOp::Wait {
        text: Some("Ready".into()),
        selector: None,
        timeout_ms,
        tab: None,
        thread_id: thread_id.clone(),
    }
}

#[gpui::test]
fn wait_polls_retries_transient_failures_and_caps_each_evaluate(cx: &mut TestAppContext) {
    let (kagan, _window, owner) = harness(cx);
    fake_page_session(cx, &kagan, &owner);
    let polls = Rc::new(Cell::new(0usize));
    let waits = Rc::new(RefCell::new(Vec::new()));
    let scripts = Rc::new(RefCell::new(Vec::new()));
    let count = polls.clone();
    let recorded = waits.clone();
    let seen = scripts.clone();
    fake_page_eval(&owner, move |script, wait| {
        seen.borrow_mut().push(script.to_owned());
        recorded.borrow_mut().push(wait);
        let poll = count.get();
        count.set(poll + 1);
        match poll {
            0 => Ok(NOT_READY.into()),
            1 => Err(OpError::Failed("navigation in progress".into())),
            _ => Ok(READY.into()),
        }
    });
    assert_eq!(dispatch_timed(cx, wait_op(&owner, 500)), Ok(OpResult::Done));
    assert_eq!(polls.get(), 3);
    let waits = waits.borrow();
    assert_eq!(waits.len(), 3);
    assert!(
        waits
            .iter()
            .all(|wait| *wait > Duration::ZERO && *wait <= Duration::from_millis(500)),
        "{waits:?}"
    );
    assert!(
        scripts
            .borrow()
            .iter()
            .all(|script| script.contains("Ready"))
    );
}

#[gpui::test]
fn wait_times_out_when_the_condition_never_holds(cx: &mut TestAppContext) {
    let (kagan, _window, owner) = harness(cx);
    fake_page_session(cx, &kagan, &owner);
    let polls = Rc::new(Cell::new(0usize));
    let count = polls.clone();
    fake_page_eval(&owner, move |_, _| {
        count.set(count.get() + 1);
        Ok(NOT_READY.into())
    });
    assert_eq!(
        dispatch_timed(cx, wait_op(&owner, 20)),
        Err(OpError::Failed("wait timed out after 20 ms".into()))
    );
    assert!(polls.get() >= 1);
}

#[gpui::test]
fn wait_propagates_invalid_and_not_found_replies_immediately(cx: &mut TestAppContext) {
    let (kagan, _window, owner) = harness(cx);
    fake_page_session(cx, &kagan, &owner);
    for (reply, expected) in [
        (
            r#"{"ok":false,"code":"invalid","message":"invalid CSS selector \"[\": bad"}"#,
            OpError::Invalid(r#"invalid CSS selector "[": bad"#.into()),
        ),
        (
            r#"{"ok":false,"code":"not-found","message":"gone"}"#,
            OpError::NotFound("gone".into()),
        ),
    ] {
        let polls = Rc::new(Cell::new(0usize));
        let count = polls.clone();
        let reply = reply.to_owned();
        fake_page_eval(&owner, move |_, _| {
            count.set(count.get() + 1);
            Ok(reply.clone())
        });
        assert_eq!(dispatch_timed(cx, wait_op(&owner, 500)), Err(expected));
        assert_eq!(polls.get(), 1);
    }
}

#[gpui::test]
fn wait_ends_when_the_page_is_closed_or_taken_back_mid_wait(cx: &mut TestAppContext) {
    let (kagan, _window, owner) = harness(cx);
    let other = thread("thr_other");
    fake_page_session(cx, &kagan, &owner);
    let polls = Rc::new(Cell::new(0usize));
    let count = polls.clone();
    fake_page_eval(&owner, move |_, _| {
        count.set(count.get() + 1);
        Ok(NOT_READY.into())
    });
    let receiver = spawn_dispatch(cx, wait_op(&owner, 10_000));
    let mut closed = false;
    let mut answer = None;
    crate::tests::kagan::wait_until(cx, |cx| {
        if !closed && polls.get() > 0 {
            cx.update(|cx| {
                kagan.update(cx, |kagan, _| {
                    kagan.browser.session_mut(&owner).tabs.active_mut().page = BrowserPage::Closed;
                });
            });
            closed = true;
        }
        answer = receiver.try_recv().ok();
        answer.is_some()
    });
    assert_eq!(answer.unwrap(), Err(OpError::NotFound(ENDED.into())));

    fake_page_session(cx, &kagan, &other);
    let polls = Rc::new(Cell::new(0usize));
    let count = polls.clone();
    fake_page_eval(&other, move |_, _| {
        count.set(count.get() + 1);
        Ok(NOT_READY.into())
    });
    let receiver = spawn_dispatch(cx, wait_op(&other, 10_000));
    let mut taken = false;
    let mut answer = None;
    crate::tests::kagan::wait_until(cx, |cx| {
        if !taken && polls.get() > 0 {
            cx.update(|cx| {
                kagan.update(cx, |kagan, _| {
                    kagan.browser.session_mut(&other).agent = None;
                });
            });
            taken = true;
        }
        answer = receiver.try_recv().ok();
        answer.is_some()
    });
    assert_eq!(answer.unwrap(), Err(OpError::NotFound(ENDED.into())));
}

#[gpui::test]
fn snapshot_diff_uses_the_previous_tab_snapshot_and_resets_on_url_change(cx: &mut TestAppContext) {
    let (kagan, _window, owner) = harness(cx);
    fake_page_session(cx, &kagan, &owner);
    let reply = |url: &str, controls: &[(&str, &str, Option<&str>)], text: &str| {
        let controls: Vec<serde_json::Value> = controls
            .iter()
            .enumerate()
            .map(|(index, (role, name, value))| {
                serde_json::json!({
                    "ref": index + 1,
                    "role": role,
                    "name": name,
                    "value": value,
                    "focused": false,
                    "disabled": false,
                    "checked": null,
                })
            })
            .collect();
        serde_json::json!({
            "ok": true,
            "url": url,
            "title": "",
            "controls": controls,
            "text": text,
            "truncated": false,
        })
        .to_string()
    };
    let controls: Vec<(&str, &str, Option<&str>)> = (1..=12)
        .map(|index| {
            (
                "button",
                Box::leak(format!("Item {index}").into_boxed_str()) as &str,
                None,
            )
        })
        .collect();
    let mut changed = controls.clone();
    changed[1].2 = Some("changed");
    let replies = Rc::new(RefCell::new(Vec::new()));
    {
        let mut queue = replies.borrow_mut();
        queue.push(reply("https://example.test/", &controls, "same"));
        queue.push(reply("https://example.test/", &changed, "same"));
        queue.push(reply("https://example.test/next", &controls, "same"));
    }
    let queue = replies.clone();
    fake_page_eval(&owner, move |script, _| {
        if script.contains("refs.push(element)") {
            Ok(queue.borrow_mut().remove(0))
        } else {
            Ok(READY.into())
        }
    });
    let snap = |diff| BrowserOp::Snapshot {
        diff,
        tab: None,
        thread_id: owner.clone(),
    };
    assert_eq!(
        dispatch(cx, snap(false)),
        Ok(OpResult::BrowserSnapshot(
            crate::kagan::browser::snapshot::parse_snapshot(&reply(
                "https://example.test/",
                &controls,
                "same"
            ))
            .expect("full snapshot")
        ))
    );
    let Ok(OpResult::BrowserSnapshot(diff)) = dispatch(cx, snap(true)) else {
        panic!("a diff snapshot");
    };
    assert_eq!(diff.controls.len(), 1);
    assert_eq!(diff.controls[0].ref_id, 2);
    assert_eq!(diff.controls[0].value.as_deref(), Some("changed"));
    assert!(
        diff.text.contains("... 11 unchanged controls"),
        "{}",
        diff.text
    );
    let Ok(OpResult::BrowserSnapshot(full)) = dispatch(cx, snap(true)) else {
        panic!("a full snapshot on URL change");
    };
    assert_eq!(full.controls.len(), 12);
    assert_eq!(full.text, "same");
}

fn repeated_controls_reply(url: &str, text: &str) -> String {
    let controls: Vec<serde_json::Value> = (1..=12)
        .map(|index| {
            serde_json::json!({
                "ref": index,
                "role": "button",
                "name": format!("Item {index}"),
                "value": null,
                "focused": false,
                "disabled": false,
                "checked": null,
            })
        })
        .collect();
    serde_json::json!({
        "ok": true,
        "url": url,
        "title": "",
        "controls": controls,
        "text": text,
        "truncated": false,
    })
    .to_string()
}

#[gpui::test]
fn reload_and_open_reset_the_same_url_snapshot_baseline(cx: &mut TestAppContext) {
    let (kagan, window, owner) = harness(cx);
    fake_page_session(cx, &kagan, &owner);
    let reply = repeated_controls_reply("https://example.test/", "same");
    fake_page_eval(&owner, move |_, _| Ok(reply.clone()));
    let snap = |diff| BrowserOp::Snapshot {
        diff,
        tab: None,
        thread_id: owner.clone(),
    };
    let Ok(OpResult::BrowserSnapshot(full)) = dispatch(cx, snap(false)) else {
        panic!("a full snapshot");
    };
    assert_eq!(full.controls.len(), 12);

    assert_eq!(
        dispatch(
            cx,
            BrowserOp::Reload {
                tab: None,
                thread_id: owner.clone(),
            }
        ),
        Ok(OpResult::Done)
    );
    let Ok(OpResult::BrowserSnapshot(after_reload)) = dispatch(cx, snap(true)) else {
        panic!("a snapshot after reload");
    };
    assert_eq!(after_reload, full);

    let opened = cx
        .update_window(window, |_, window, cx| {
            kagan.update(cx, |kagan, cx| {
                kagan
                    .begin_open(
                        &owner,
                        None,
                        &page_url("https://example.test/").expect("a URL"),
                        Instant::now(),
                        window,
                        cx,
                    )
                    .map(|_| ())
            })
        })
        .expect("a window");
    assert_eq!(opened, Ok(()));
    let Ok(OpResult::BrowserSnapshot(after_open)) = dispatch(cx, snap(true)) else {
        panic!("a snapshot after open");
    };
    assert_eq!(after_open, full);
}

#[gpui::test]
fn tab_close_and_session_end_evict_cached_snapshots(cx: &mut TestAppContext) {
    let (kagan, window, owner) = harness(cx);
    cx.update_window(window, |_, window, cx| {
        kagan.update(cx, |kagan, cx| kagan.select(owner.clone(), window, cx));
    })
    .expect("a window");
    fake_page_session(cx, &kagan, &owner);
    let reply = repeated_controls_reply("https://example.test/", "same");
    fake_page_eval(&owner, move |_, _| Ok(reply.clone()));
    assert!(matches!(
        dispatch(
            cx,
            BrowserOp::Snapshot {
                diff: false,
                tab: None,
                thread_id: owner.clone(),
            }
        ),
        Ok(OpResult::BrowserSnapshot(_))
    ));
    let cached = |cx: &mut TestAppContext, id: &ThreadId| {
        cx.update(|cx| {
            kagan
                .read(cx)
                .browser
                .sessions
                .get(id)
                .is_some_and(|session| !session.snapshots.is_empty())
        })
    };
    assert!(cached(cx, &owner));
    assert_eq!(
        dispatch(
            cx,
            BrowserOp::TabClose {
                tab: None,
                thread_id: owner.clone(),
            }
        ),
        Ok(OpResult::Done)
    );
    assert!(
        !cached(cx, &owner),
        "closing a shown tab evicts its snapshot"
    );

    let hidden = thread("thr_hidden_close");
    fake_page_session(cx, &kagan, &hidden);
    let reply = repeated_controls_reply("https://example.test/", "same");
    fake_page_eval(&hidden, move |_, _| Ok(reply.clone()));
    assert!(matches!(
        dispatch(
            cx,
            BrowserOp::Snapshot {
                diff: false,
                tab: None,
                thread_id: hidden.clone(),
            }
        ),
        Ok(OpResult::BrowserSnapshot(_))
    ));
    assert!(cached(cx, &hidden));
    assert_eq!(
        dispatch(
            cx,
            BrowserOp::TabClose {
                tab: None,
                thread_id: hidden.clone(),
            }
        ),
        Ok(OpResult::Done)
    );
    assert!(
        !cached(cx, &hidden),
        "closing a hidden tab evicts its snapshot"
    );

    let ended = thread("thr_session_end");
    fake_page_session(cx, &kagan, &ended);
    let reply = repeated_controls_reply("https://example.test/", "same");
    fake_page_eval(&ended, move |_, _| Ok(reply.clone()));
    assert!(matches!(
        dispatch(
            cx,
            BrowserOp::Snapshot {
                diff: false,
                tab: None,
                thread_id: ended.clone(),
            }
        ),
        Ok(OpResult::BrowserSnapshot(_))
    ));
    assert!(cached(cx, &ended));
    assert_eq!(
        dispatch(
            cx,
            BrowserOp::Close {
                thread_id: ended.clone(),
            }
        ),
        Ok(OpResult::Done)
    );
    assert!(!cached(cx, &ended), "ending the drive evicts snapshots");
}

#[gpui::test]
fn console_returns_entries_clears_and_keeps_the_newest_200(cx: &mut TestAppContext) {
    let (kagan, _window, owner) = harness(cx);
    fake_page_session(cx, &kagan, &owner);
    let scripts = Rc::new(RefCell::new(Vec::new()));
    let seen = scripts.clone();
    let reply = r#"{"ok":true,"entries":[{"level":"log","message":"first"},{"level":"error","message":"boom"}]}"#.to_owned();
    fake_page_eval(&owner, move |script, _| {
        seen.borrow_mut().push(script.to_owned());
        Ok(reply.clone())
    });
    let console = |clear| BrowserOp::Console {
        clear,
        tab: None,
        thread_id: owner.clone(),
    };
    assert_eq!(
        dispatch(cx, console(false)),
        Ok(OpResult::BrowserConsole(vec![
            BrowserConsoleEntry {
                level: "log".into(),
                message: "first".into(),
            },
            BrowserConsoleEntry {
                level: "error".into(),
                message: "boom".into(),
            },
        ]))
    );
    let scripts = Rc::new(RefCell::new(Vec::new()));
    let seen = scripts.clone();
    let reply = r#"{"ok":true,"entries":[]}"#.to_owned();
    fake_page_eval(&owner, move |script, _| {
        seen.borrow_mut().push(script.to_owned());
        Ok(reply.clone())
    });
    assert_eq!(
        dispatch(cx, console(true)),
        Ok(OpResult::BrowserConsole(Vec::new()))
    );
    assert!(scripts.borrow()[0].contains("if (true &&"));
    let many = serde_json::json!({
        "ok": true,
        "entries": (0..250).map(|index| serde_json::json!({"level": "log", "message": format!("{index}")})).collect::<Vec<_>>()
    })
    .to_string();
    fake_page_eval(&owner, move |_, _| Ok(many.clone()));
    let Ok(OpResult::BrowserConsole(entries)) = dispatch(cx, console(false)) else {
        panic!("console entries");
    };
    assert_eq!(entries.len(), 200);
    assert_eq!(entries[0].message, "50");
    assert_eq!(entries[199].message, "249");
}

#[gpui::test]
fn eval_returns_results_errors_and_refuses_a_thenable(cx: &mut TestAppContext) {
    let (kagan, _window, owner) = harness(cx);
    fake_page_session(cx, &kagan, &owner);
    let scripts = Rc::new(RefCell::new(Vec::new()));
    let seen = scripts.clone();
    fake_page_eval(&owner, move |script, _| {
        seen.borrow_mut().push(script.to_owned());
        Ok(r#"{"ok":true,"json":"{\"sum\":2}"}"#.into())
    });
    let eval = |js: &str| BrowserOp::Eval {
        js: js.into(),
        tab: None,
        thread_id: owner.clone(),
    };
    assert_eq!(
        dispatch(cx, eval("({ sum: 1 + 1 })")),
        Ok(OpResult::BrowserEval(serde_json::json!({"sum": 2})))
    );
    let script = scripts.borrow()[0].clone();
    assert!(script.contains("(0, eval)"), "{script}");
    assert!(
        script.contains(r#"typeof value.then === "function""#),
        "{script}"
    );
    assert!(
        script.contains(&serde_json::to_string(EVAL_ASYNC).expect("quoted message")),
        "{script}"
    );
    fake_page_eval(&owner, |_, _| {
        Ok(r#"{"ok":false,"code":"failed","message":"ReferenceError: nope"}"#.into())
    });
    assert_eq!(
        dispatch(cx, eval("nope")),
        Err(OpError::Failed("ReferenceError: nope".into()))
    );
    let thenable = format!(
        r#"{{"ok":false,"code":"failed","message":{}}}"#,
        serde_json::to_string(EVAL_ASYNC).expect("quoted message")
    );
    fake_page_eval(&owner, move |_, _| Ok(thenable.clone()));
    assert_eq!(
        dispatch(cx, eval("Promise.resolve(1)")),
        Err(OpError::Failed(EVAL_ASYNC.into()))
    );
}

#[gpui::test]
fn a_browser_screenshot_writes_a_png_from_the_fake_page_host(cx: &mut TestAppContext) {
    let (kagan, _window, data) = crate::tests::kagan::open(cx);
    let owner = crate::tests::kagan::seed_idle_thread(cx);
    cx.update(|cx| {
        kagan.update(cx, |kagan, _| {
            kagan.drive_browser_for_test(owner.clone(), "https://example.test/");
        });
    });
    let image = kg_webview::Image::from_pixel(4, 3, image::Rgba([12, 34, 56, 255]));
    fake_page_capture(&owner, image.clone());

    let path = data.path().join("browser.png");
    let explicit = Op::Browser(BrowserOp::Screenshot {
        path: Some(path.clone()),
        thread_id: owner.clone(),
        tab: None,
    });
    let task = cx.update(|cx| Workspace::dispatch(explicit, cx));
    assert_eq!(
        cx.foreground_executor().block_test(task),
        Ok(OpResult::Capture {
            path: path.display().to_string(),
            current: true,
        })
    );
    let saved = image::open(&path).expect("screenshot is a PNG").to_rgba8();
    assert_eq!(saved, image);

    let defaulted = Op::Browser(BrowserOp::Screenshot {
        path: None,
        thread_id: owner,
        tab: None,
    });
    let task = cx.update(|cx| Workspace::dispatch(defaulted, cx));
    let Ok(OpResult::Capture {
        path,
        current: true,
    }) = cx.foreground_executor().block_test(task)
    else {
        panic!("browser screenshot answers with the saved path");
    };
    assert!(
        std::fs::canonicalize(&path).unwrap().starts_with(
            std::fs::canonicalize(data.path())
                .unwrap()
                .join("screenshots")
        )
    );
    assert_eq!(
        image::open(&path).expect("screenshot is a PNG").to_rgba8(),
        image
    );
}

#[gpui::test]
fn browser_tabs_list_create_select_close_and_default_to_the_active_tab(cx: &mut TestAppContext) {
    let (kagan, _window, owner) = harness(cx);
    cx.update(|cx| {
        kagan.update(cx, |kagan, _| {
            kagan.drive_browser_for_test(owner.clone(), "https://example.test/start");
        });
    });

    let first = tabs(cx, &owner);
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].id, 1);
    assert!(first[0].active);
    assert_eq!(first[0].url, "https://example.test/start");
    assert_eq!(first[0].title, "example.test");

    assert_eq!(
        dispatch(
            cx,
            BrowserOp::TabNew {
                url: None,
                thread_id: owner.clone()
            }
        ),
        Ok(OpResult::Done)
    );
    let created = tabs(cx, &owner);
    assert_eq!(created.len(), 2);
    assert_eq!(created[1].id, 2);
    assert!(created[1].active);
    assert_eq!(created[1].title, "New tab");

    assert_eq!(
        dispatch(
            cx,
            BrowserOp::TabSelect {
                tab: 1,
                thread_id: owner.clone()
            }
        ),
        Ok(OpResult::Done)
    );
    let selected = tabs(cx, &owner);
    assert!(selected[0].active);
    assert!(!selected[1].active);

    assert_eq!(
        dispatch(
            cx,
            BrowserOp::Status {
                tab: Some(99),
                thread_id: owner.clone()
            }
        ),
        Err(OpError::NotFound("tab 99 does not exist".into()))
    );

    assert_eq!(
        dispatch(
            cx,
            BrowserOp::TabClose {
                tab: None,
                thread_id: owner.clone()
            }
        ),
        Ok(OpResult::Done)
    );
    let remaining = tabs(cx, &owner);
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].id, 2);
    assert!(remaining[0].active);

    assert_eq!(
        dispatch(
            cx,
            BrowserOp::TabClose {
                tab: Some(2),
                thread_id: owner.clone()
            }
        ),
        Ok(OpResult::Done)
    );
    let fresh = tabs(cx, &owner);
    assert_eq!(fresh.len(), 1);
    assert_ne!(fresh[0].id, 2);
    assert!(fresh[0].active);
    assert_eq!(fresh[0].title, "New tab");
}

#[gpui::test]
fn close_ends_the_drive_after_a_new_empty_tab(cx: &mut TestAppContext) {
    let (kagan, _window, owner) = harness(cx);
    cx.update(|cx| {
        kagan.update(cx, |kagan, _| {
            kagan.drive_browser_for_test(owner.clone(), "https://example.test/start");
        });
    });
    assert_eq!(
        dispatch(
            cx,
            BrowserOp::TabNew {
                url: None,
                thread_id: owner.clone(),
            }
        ),
        Ok(OpResult::Done)
    );
    assert_eq!(
        dispatch(
            cx,
            BrowserOp::Close {
                thread_id: owner.clone(),
            }
        ),
        Ok(OpResult::Done)
    );
    assert!(
        cx.update(|cx| kagan
            .read(cx)
            .browser_driver_for_thread_for_test(&owner)
            .is_none()),
        "close ends the drive on an empty active tab"
    );
}

fn page_count(session: &ThreadBrowser) -> usize {
    session.page_count()
}

fn fake_session(kagan: &mut Kagan, id: &ThreadId, url: &str, page: u64) {
    let session = kagan.browser.session_mut(id);
    let tab = session.tabs.active_id();
    let tab = session.tabs.find_mut(tab).expect("the active tab");
    tab.url = url.to_owned();
    tab.page = BrowserPage::Fake(gpui::EntityId::from(page));
}

fn agent_url(cx: &mut TestAppContext, kagan: &Entity<Kagan>, id: &ThreadId) -> Option<String> {
    cx.update(|cx| {
        kagan
            .read(cx)
            .browser
            .sessions
            .get(id)
            .and_then(|session| session.agent.as_ref())
            .map(|agent| agent.url.clone())
    })
}

#[gpui::test]
fn hidden_un_driven_pages_are_capped_without_evicting_a_driven_page(cx: &mut TestAppContext) {
    let (kagan, _window, _owner) = harness(cx);
    let driven = thread("thr_driven");
    let idle: Vec<ThreadId> = (0..6)
        .map(|index| thread(&format!("thr_idle_{index}")))
        .collect();
    cx.update(|cx| {
        kagan.update(cx, |kagan, cx| {
            for (index, id) in std::iter::once(&driven).chain(&idle).enumerate() {
                fake_session(
                    kagan,
                    id,
                    &format!("https://session{index}.test/"),
                    index as u64 + 1,
                );
                if id == &driven {
                    kagan.browser.session_mut(id).agent = Some(Agent {
                        thread: driven.clone(),
                        url: "https://driven.test/".into(),
                        used: Instant::now(),
                    });
                }
            }
            kagan.browser.sync_page(None, false, cx);
        });
    });
    let counts = cx.update(|cx| {
        let kagan = kagan.read(cx);
        (
            page_count(kagan.browser.sessions.get(&driven).unwrap()),
            idle.iter()
                .map(|id| page_count(kagan.browser.sessions.get(id).unwrap()))
                .collect::<Vec<_>>(),
        )
    });
    assert_eq!(counts.0, 1, "the driven page stays alive");
    assert_eq!(counts.1, vec![0, 0, 1, 1, 1, 1]);
}

#[gpui::test]
fn switching_to_the_oldest_thread_keeps_its_pages(cx: &mut TestAppContext) {
    let (kagan, window, _data) = crate::tests::kagan::open(cx);
    with_sh(cx);
    let _owner = crate::tests::kagan::seed_idle_thread(cx);
    let threads = crate::tests::kagan::seed_idle_threads(cx, 5);
    cx.update_window(window, |_, window, cx| {
        kagan.update(cx, |kagan, cx| kagan.select(threads[4].clone(), window, cx));
    })
    .expect("a window");
    cx.update(|cx| {
        kagan.update(cx, |kagan, cx| {
            for (index, id) in threads.iter().enumerate() {
                fake_session(
                    kagan,
                    id,
                    &format!("https://t{index}.test/"),
                    index as u64 + 1,
                );
            }
            kagan.browser.sync_page(Some(&threads[4]), false, cx);
        });
    });
    cx.update_window(window, |_, window, cx| {
        kagan.update(cx, |kagan, cx| kagan.select(threads[0].clone(), window, cx));
    })
    .expect("a window");
    cx.run_until_parked();
    let oldest = &threads[0];
    let tabs = cx.update(|cx| kagan.read(cx).browser_tabs_for_thread_for_test(oldest));
    assert_eq!(tabs.len(), 1);
    assert_eq!(tabs[0].2, "t0.test");
    let pages = cx.update(|cx| {
        page_count(
            kagan
                .read(cx)
                .browser
                .sessions
                .get(oldest)
                .expect("the oldest session"),
        )
    });
    assert_eq!(pages, 1, "the destination thread keeps its page");
}

#[gpui::test]
fn evicting_a_hidden_session_keeps_its_tabs_and_urls(cx: &mut TestAppContext) {
    let (kagan, _window, _owner) = harness(cx);
    let old = thread("thr_old");
    cx.update(|cx| {
        kagan.update(cx, |kagan, cx| {
            fake_session(kagan, &old, "https://old.test/", 1);
            {
                let session = kagan.browser.session_mut(&old);
                let next = session.tabs.push_new();
                session.tabs.find_mut(next).expect("new tab").url = "https://next-old.test/".into();
            }
            for index in 0..5u64 {
                let id = thread(&format!("thr_new_{index}"));
                fake_session(kagan, &id, &format!("https://new{index}.test/"), index + 2);
            }
            kagan.browser.sync_page(None, false, cx);
        });
    });
    let tabs = cx.update(|cx| kagan.read(cx).browser_tabs_for_thread_for_test(&old));
    assert_eq!(tabs.len(), 2);
    assert!(
        tabs.iter()
            .any(|(_, active, title)| *active && title == "next-old.test")
    );
    assert!(tabs.iter().any(|(_, _, title)| title == "old.test"));
    let pages = cx.update(|cx| {
        page_count(
            kagan
                .read(cx)
                .browser
                .sessions
                .get(&old)
                .expect("the old session"),
        )
    });
    assert_eq!(pages, 0);
}

#[gpui::test]
fn a_failed_open_on_a_new_thread_leaves_no_session(cx: &mut TestAppContext) {
    let (kagan, window, _owner) = harness(cx);
    let fresh = thread("thr_fresh");
    let url = page_url("example.com").expect("a URL");
    let result = cx
        .update_window(window, |_, window, cx| {
            kagan.update(cx, |kagan, cx| {
                kagan.begin_open(&fresh, Some(99), &url, Instant::now(), window, cx)
            })
        })
        .expect("a window");
    assert!(matches!(result, Err(OpError::NotFound(_))));
    assert!(!cx.update(|cx| kagan.read(cx).browser_has_session_for_test(&fresh)));
}

#[gpui::test]
fn the_address_shows_the_scratch_tabs_url(cx: &mut TestAppContext) {
    let (kagan, window, _data) = crate::tests::kagan::open_empty(cx);
    cx.update_window(window, |_, window, cx| {
        kagan.update(cx, |kagan, cx| {
            let tab = kagan.browser.scratch.tabs.active_id();
            kagan
                .browser
                .scratch
                .tabs
                .find_mut(tab)
                .expect("the active tab")
                .url = "https://scratch.test/".into();
            kagan.sync_browser_address(window, cx);
        });
    })
    .expect("a window");
    let address = cx.update(|cx| crate::kagan::screen_read::browser_address(kagan.read(cx), cx));
    assert_eq!(address, "https://scratch.test/");
}

#[gpui::test]
fn manual_tab_switches_keep_the_agent_url_current(cx: &mut TestAppContext) {
    let (kagan, window, owner) = harness(cx);
    cx.update_window(window, |_, window, cx| {
        kagan.update(cx, |kagan, cx| kagan.select(owner.clone(), window, cx));
    })
    .expect("a window");
    cx.update(|cx| {
        kagan.update(cx, |kagan, _| {
            kagan.drive_browser_for_test(owner.clone(), "https://first.test/");
        });
    });
    let first = cx.update(|cx| {
        kagan
            .read(cx)
            .browser
            .sessions
            .get(&owner)
            .expect("the session")
            .displayed_tab_id()
    });
    let second = cx
        .update_window(window, |_, window, cx| {
            kagan.update(cx, |kagan, cx| kagan.new_browser_tab(window, cx))
        })
        .expect("a window");
    assert_eq!(agent_url(cx, &kagan, &owner).as_deref(), Some(""));
    cx.update(|cx| {
        kagan.update(cx, |kagan, _| {
            let session = kagan.browser.sessions.get_mut(&owner).expect("the session");
            session.tabs.find_mut(second).expect("the new tab").url = "https://second.test/".into();
        });
    });
    for (tab, expected) in [
        (first, "https://first.test/"),
        (second, "https://second.test/"),
    ] {
        let selected = cx
            .update_window(window, |_, window, cx| {
                kagan.update(cx, |kagan, cx| kagan.select_browser_tab(tab, window, cx))
            })
            .expect("a window");
        assert!(selected);
        assert_eq!(agent_url(cx, &kagan, &owner).as_deref(), Some(expected));
    }
    let closed = cx
        .update_window(window, |_, window, cx| {
            kagan.update(cx, |kagan, cx| kagan.close_browser_tab(second, window, cx))
        })
        .expect("a window");
    assert!(closed);
    assert_eq!(
        agent_url(cx, &kagan, &owner).as_deref(),
        Some("https://first.test/")
    );
}

#[gpui::test]
fn deleting_a_thread_drops_its_browser_session(cx: &mut TestAppContext) {
    let (kagan, _window, owner) = harness(cx);
    cx.update(|cx| {
        kagan.update(cx, |kagan, _| {
            kagan.drive_browser_for_test(owner.clone(), "https://example.test/");
        });
    });
    assert!(cx.update(|cx| kagan.read(cx).browser_has_session_for_test(&owner)));
    let deleting = cx.update(|cx| {
        Workspace::dispatch(
            Op::Thread(ThreadOp::Delete {
                id: owner.clone(),
                approval_thread_id: None,
            }),
            cx,
        )
    });
    crate::tests::kagan::wait_until(cx, |cx| {
        cx.update(|cx| Workspace::global(cx).read(cx).approvals().next().is_some())
    });
    let asked = cx.update(|cx| {
        Workspace::global(cx)
            .read(cx)
            .approvals()
            .next()
            .expect("a delete approval")
            .id
            .clone()
    });
    let answered = cx.update(|cx| Workspace::answer_standalone(asked, "approve".into(), cx));
    cx.foreground_executor().block_test(answered).unwrap();
    cx.foreground_executor().block_test(deleting).unwrap();
    cx.run_until_parked();
    assert!(!cx.update(|cx| kagan.read(cx).browser_has_session_for_test(&owner)));
}

#[gpui::test]
fn archiving_a_thread_drops_its_browser_session(cx: &mut TestAppContext) {
    let (kagan, _window, owner) = harness(cx);
    cx.update(|cx| {
        kagan.update(cx, |kagan, _| {
            kagan.drive_browser_for_test(owner.clone(), "https://example.test/");
        });
    });
    assert!(cx.update(|cx| kagan.read(cx).browser_has_session_for_test(&owner)));
    let task = cx
        .update(|cx| Workspace::dispatch(Op::Thread(ThreadOp::Archive { id: owner.clone() }), cx));
    cx.foreground_executor().block_test(task).unwrap();
    cx.run_until_parked();
    assert!(!cx.update(|cx| kagan.read(cx).browser_has_session_for_test(&owner)));
}
