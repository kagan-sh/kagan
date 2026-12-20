use super::{Agent, idle, reuses_existing_page};
use crate::kagan::Kagan;
use crate::kagan::browser::ThreadBrowser;
use crate::kagan::browser::page::BrowserPage;
use crate::kagan::browser::page_url;
use crate::tests::kagan::with_sh;
use gpui::{AnyWindowHandle, AppContext as _, Entity, TestAppContext};
use kg_core::Workspace;
use kg_domain::{BrowserOp, Op, OpError, OpResult, ThreadId, ThreadOp};
use std::cell::RefCell;
use std::collections::HashMap;
use std::time::{Duration, Instant};

const IDLE_ENDED: &str = "the browser session ended after 30 idle minutes";
const NO_SESSION: &str = "no browser session; run kg browser open <url> first";
const ENDED: &str = "the browser session ended";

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

fn dispatch(cx: &mut TestAppContext, op: BrowserOp) -> Result<OpResult, OpError> {
    let task = cx.update(|cx| Workspace::dispatch(Op::Browser(op), cx));
    cx.foreground_executor().block_test(task)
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
                let session = kagan.browser.session_mut(id);
                let tab = session.tabs.active_id();
                session.tabs.find_mut(tab).unwrap().page =
                    BrowserPage::Fake(gpui::EntityId::from(index as u64 + 1));
                if id == &driven {
                    session.agent = Some(Agent {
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
