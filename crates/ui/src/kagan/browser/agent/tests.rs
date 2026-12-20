use super::{Agent, idle, reuses_existing_page};
use crate::kagan::Kagan;
use crate::kagan::browser::page_url;
use crate::tests::kagan::with_sh;
use gpui::{AnyWindowHandle, AppContext as _, Entity, TestAppContext};
use kg_core::Workspace;
use kg_domain::{BrowserOp, Op, OpError, OpResult, ThreadId};
use std::cell::RefCell;
use std::collections::HashMap;
use std::time::{Duration, Instant};

const IDLE_ENDED: &str = "the browser session ended after 30 idle minutes";

thread_local! {
    static FAKE_PAGE_CAPTURES: RefCell<HashMap<ThreadId, kg_webview::Image>> =
        RefCell::new(HashMap::new());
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
    let owner = crate::tests::kagan::run_shell(cx);
    (kagan, window, owner)
}

fn stale(now: Instant) -> Instant {
    now.checked_sub(Duration::from_mins(31))
        .expect("the test clock is past the epoch plus 31 minutes")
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
                    kagan.browser.agent = Some(Agent {
                        thread: owner.clone(),
                        url: "https://example.com/".into(),
                        used: stale(now),
                    });
                    kagan.browser.tabs.active_mut().page = super::super::page::BrowserPage::Closed;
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
            cx.update(|cx| kagan.read(cx).browser.agent.is_none()),
            "the drive ended, begin={begin}"
        );
    }
}

#[gpui::test]
fn another_thread_is_refused_with_the_owners_name(cx: &mut TestAppContext) {
    let (kagan, window, owner) = harness(cx);
    let caller = thread("thr_other");
    let title = cx
        .update(|cx| {
            kagan
                .read(cx)
                .record(&owner, cx)
                .map(|thread| thread.title.clone())
        })
        .expect("the owner thread");
    let refused = OpError::Invalid(format!(
        "thread {title} is driving the browser; close it with kg browser close"
    ));
    let now = Instant::now();
    for begin in [false, true] {
        let result = cx
            .update_window(window, |_, window, cx| {
                kagan.update(cx, |kagan, cx| {
                    kagan.browser.agent = Some(Agent {
                        thread: owner.clone(),
                        url: String::new(),
                        used: now,
                    });
                    kagan.browser.tabs.active_mut().page = super::super::page::BrowserPage::Closed;
                    if begin {
                        kagan
                            .begin_open(
                                &caller,
                                None,
                                &page_url("example.com").expect("a URL"),
                                now,
                                window,
                                cx,
                            )
                            .map(|_| ())
                    } else {
                        kagan.require(&caller, None, now, window, cx).map(|_| ())
                    }
                })
            })
            .expect("a window");
        assert_eq!(result, Err(refused.clone()), "begin={begin}");
        assert!(
            cx.update(|cx| kagan.read(cx).browser.agent.is_some()),
            "the owner keeps the drive, begin={begin}"
        );
    }
}

#[gpui::test]
fn a_browser_screenshot_writes_a_png_from_the_fake_page_host(cx: &mut TestAppContext) {
    let (kagan, _window, data) = crate::tests::kagan::open(cx);
    let owner = crate::tests::kagan::run_shell(cx);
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
    let dispatch = |cx: &mut TestAppContext, op: BrowserOp| {
        let task = cx.update(|cx| Workspace::dispatch(Op::Browser(op), cx));
        cx.foreground_executor().block_test(task)
    };
    let tabs = |cx: &mut TestAppContext| {
        let Ok(OpResult::BrowserTabs(tabs)) = dispatch(
            cx,
            BrowserOp::Tabs {
                thread_id: owner.clone(),
            },
        ) else {
            panic!("browser tabs");
        };
        tabs
    };

    let first = tabs(cx);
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
    let created = tabs(cx);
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
    let selected = tabs(cx);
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
    let remaining = tabs(cx);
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
    let fresh = tabs(cx);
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
    let dispatch = |cx: &mut TestAppContext, op: BrowserOp| {
        let task = cx.update(|cx| Workspace::dispatch(Op::Browser(op), cx));
        cx.foreground_executor().block_test(task)
    };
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
        cx.update(|cx| kagan.read(cx).browser_driver_for_test().is_none()),
        "close ends the drive on an empty active tab"
    );
}
