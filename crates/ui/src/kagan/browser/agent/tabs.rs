use std::time::Instant;

use gpui::{AnyWindowHandle, AsyncApp, Entity};
use kg_domain::{BrowserTabView, OpError, OpResult, ThreadId};

use crate::kagan::Kagan;
use crate::kagan::browser::agent::session::{on_window, typed_url, wait_for_load};
use crate::kagan::browser::state::ThreadBrowser;

pub(super) fn list(
    kagan: &Entity<Kagan>,
    handle: AnyWindowHandle,
    thread_id: &ThreadId,
    cx: &mut AsyncApp,
) -> Result<OpResult, OpError> {
    let list = on_window(kagan, handle, cx, |kagan, window, cx| {
        let now = Instant::now();
        kagan.check_driver(thread_id, now, window, cx)?;
        let session = kagan.browser.session_mut(thread_id);
        if let Some(agent) = &mut session.agent {
            agent.used = now;
        }
        Ok::<_, OpError>(views(session))
    })??;
    Ok(OpResult::BrowserTabs(list))
}

pub(super) async fn new(
    kagan: &Entity<Kagan>,
    handle: AnyWindowHandle,
    thread_id: &ThreadId,
    typed: Option<&str>,
    cx: &mut AsyncApp,
) -> Result<OpResult, OpError> {
    let url = typed.map(typed_url).transpose()?;
    let page = on_window(kagan, handle, cx, |kagan, window, cx| {
        let now = Instant::now();
        kagan.check_driver(thread_id, now, window, cx)?;
        let shown = kagan.shown_thread(cx).as_ref() == Some(thread_id);
        let (previous, id) = {
            let session = kagan.browser.session_mut(thread_id);
            let previous = session.tabs.active_id();
            let id = session.tabs.push_new();
            (previous, id)
        };
        if shown {
            kagan.browser.menu = None;
            kagan.sync_browser_address(window, cx);
        }
        if let Some(url) = &url {
            let page = match kagan
                .browser
                .session_mut(thread_id)
                .agent_page_for(id, url, window, cx)
            {
                Ok(page) => page,
                Err(error) => {
                    let session = kagan.browser.session_mut(thread_id);
                    session.tabs.close(id);
                    session.tabs.select(previous);
                    if shown {
                        kagan.sync_browser_address(window, cx);
                    }
                    kagan.sync_browser(cx);
                    cx.notify();
                    return Err(OpError::Failed(error));
                }
            };
            {
                let session = kagan.browser.session_mut(thread_id);
                if let Some(tab) = session.tabs.find_mut(id) {
                    tab.page.open(page.clone());
                    url.as_str().clone_into(&mut tab.url);
                    tab.note = None;
                    tab.passkey_blocked = false;
                }
                if let Some(agent) = &mut session.agent {
                    agent.used = now;
                    url.as_str().clone_into(&mut agent.url);
                }
            }
            kagan.show_browser_for(thread_id, window, cx);
            kagan.follow_address(page.clone(), cx);
            kagan.sync_browser(cx);
            cx.notify();
            Ok(Some(page))
        } else {
            {
                let session = kagan.browser.session_mut(thread_id);
                if let Some(agent) = &mut session.agent {
                    agent.used = now;
                    agent.url.clear();
                }
            }
            kagan.show_browser_for(thread_id, window, cx);
            kagan.sync_browser(cx);
            cx.notify();
            Ok(None)
        }
    })??;
    if let Some(page) = page {
        wait_for_load(kagan, handle, &page, cx).await;
    }
    Ok(OpResult::Done)
}

pub(super) fn select(
    kagan: &Entity<Kagan>,
    handle: AnyWindowHandle,
    thread_id: &ThreadId,
    tab: u32,
    cx: &mut AsyncApp,
) -> Result<OpResult, OpError> {
    on_window(kagan, handle, cx, |kagan, window, cx| {
        let now = Instant::now();
        kagan.check_driver(thread_id, now, window, cx)?;
        let shown = kagan.shown_thread(cx).as_ref() == Some(thread_id);
        if shown {
            if !kagan.select_browser_tab(tab, window, cx) {
                return Err(OpError::NotFound(format!("tab {tab} does not exist")));
            }
        } else {
            let session = kagan.browser.session_mut(thread_id);
            if !session.tabs.select(tab) {
                return Err(OpError::NotFound(format!("tab {tab} does not exist")));
            }
        }
        {
            let session = kagan.browser.session_mut(thread_id);
            let url = session.tabs.active().url.clone();
            if let Some(agent) = &mut session.agent {
                agent.used = now;
                agent.url = url;
            }
        }
        kagan.show_browser_for(thread_id, window, cx);
        kagan.sync_browser(cx);
        cx.notify();
        Ok(OpResult::Done)
    })?
}

pub(super) fn close(
    kagan: &Entity<Kagan>,
    handle: AnyWindowHandle,
    thread_id: &ThreadId,
    tab: Option<u32>,
    cx: &mut AsyncApp,
) -> Result<OpResult, OpError> {
    on_window(kagan, handle, cx, |kagan, window, cx| {
        let now = Instant::now();
        kagan.check_driver(thread_id, now, window, cx)?;
        let shown = kagan.shown_thread(cx).as_ref() == Some(thread_id);
        let id = {
            let session = kagan.browser.session_mut(thread_id);
            tab.unwrap_or_else(|| session.tabs.active_id())
        };
        if shown {
            if !kagan.close_browser_tab(id, window, cx) {
                return Err(OpError::NotFound(format!("tab {id} does not exist")));
            }
        } else {
            let session = kagan.browser.session_mut(thread_id);
            if session.tabs.index_of(id).is_none() {
                return Err(OpError::NotFound(format!("tab {id} does not exist")));
            }
            let was_active = session.tabs.active_id() == id;
            if was_active {
                session.sync_page(false, cx);
            }
            session.tabs.close(id);
            session.snapshots.remove(&id);
        }
        {
            let session = kagan.browser.session_mut(thread_id);
            let url = session.tabs.active().url.clone();
            if let Some(agent) = &mut session.agent {
                agent.used = now;
                agent.url = url;
            }
        }
        kagan.sync_browser(cx);
        cx.notify();
        Ok(OpResult::Done)
    })?
}

fn views(session: &ThreadBrowser) -> Vec<BrowserTabView> {
    let active = session.tabs.active_id();
    session
        .tabs
        .tabs()
        .iter()
        .map(|tab| BrowserTabView {
            id: tab.id,
            active: tab.id == active,
            url: tab.url.clone(),
            title: tab.label(),
        })
        .collect()
}
