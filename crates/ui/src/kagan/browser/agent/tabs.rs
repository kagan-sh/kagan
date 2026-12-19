use std::time::Instant;

use gpui::{AnyWindowHandle, AsyncApp, Entity};
use kg_domain::{BrowserTabView, OpError, OpResult, ThreadId};

use super::{on_window, typed_url, wait_for_load};
use crate::kagan::Kagan;

pub(super) fn list(
    kagan: &Entity<Kagan>,
    handle: AnyWindowHandle,
    thread_id: &ThreadId,
    cx: &mut AsyncApp,
) -> Result<OpResult, OpError> {
    let list = on_window(kagan, handle, cx, |kagan, window, cx| {
        let now = Instant::now();
        kagan.check_driver(thread_id, now, window, cx)?;
        if let Some(agent) = &mut kagan.browser.agent {
            agent.used = now;
        }
        Ok::<_, OpError>(views(kagan))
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
        let previous = kagan.browser.tabs.active_id();
        let id = kagan.new_browser_tab(window, cx);
        if let Some(url) = &url {
            let page = match kagan.browser.page_for(id, url, window, cx) {
                Ok(page) => page,
                Err(error) => {
                    kagan.browser.tabs.close(id);
                    kagan.browser.tabs.select(previous);
                    kagan.sync_browser_address(window, cx);
                    kagan.sync_browser(cx);
                    cx.notify();
                    return Err(OpError::Failed(error));
                }
            };
            if let Some(tab) = kagan.browser.tabs.find_mut(id) {
                tab.page.open(page.clone());
                url.as_str().clone_into(&mut tab.url);
                tab.note = None;
                tab.passkey_blocked = false;
            }
            if let Some(agent) = &mut kagan.browser.agent {
                agent.tab = id;
                agent.used = now;
                url.as_str().clone_into(&mut agent.url);
            }
            kagan.show_browser_for(thread_id, window, cx);
            kagan.follow_address(page.clone(), cx);
            kagan.sync_browser(cx);
            cx.notify();
            Ok(Some(page))
        } else {
            if let Some(agent) = &mut kagan.browser.agent {
                agent.tab = id;
                agent.used = now;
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
        if !kagan.select_browser_tab(tab, window, cx) {
            return Err(OpError::NotFound(format!("tab {tab} does not exist")));
        }
        if let Some(agent) = &mut kagan.browser.agent {
            agent.used = now;
            if let Some(url) = kagan
                .browser
                .tabs
                .find(tab)
                .map(|tab| tab.url.clone())
                .filter(|url| !url.is_empty())
            {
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
        let id = tab.unwrap_or_else(|| kagan.browser.tabs.active_id());
        if !kagan.close_browser_tab(id, window, cx) {
            return Err(OpError::NotFound(format!("tab {id} does not exist")));
        }
        if let Some(agent) = &mut kagan.browser.agent {
            agent.used = now;
        }
        let agent_tab = kagan.browser.agent.as_ref().map(|agent| agent.tab);
        if let Some(url) = agent_tab
            .and_then(|id| kagan.browser.tabs.find(id))
            .map(|tab| tab.url.clone())
            .filter(|url| !url.is_empty())
            && let Some(agent) = &mut kagan.browser.agent
        {
            agent.url = url;
        }
        kagan.sync_browser(cx);
        cx.notify();
        Ok(OpResult::Done)
    })?
}

fn views(kagan: &Kagan) -> Vec<BrowserTabView> {
    let active = kagan.browser.tabs.active_id();
    kagan
        .browser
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
