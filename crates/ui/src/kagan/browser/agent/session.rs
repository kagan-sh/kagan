use crate::kagan::browser::address;
use crate::{
    kagan::{Kagan, browser::state::ThreadBrowser},
    web_page::WebPage,
};
use gpui::{AnyWindowHandle, AppContext as _, AsyncApp, Context, Entity, Window};
use kg_domain::{OpError, ThreadId};
use std::time::{Duration, Instant};

pub(super) const NEEDS_WINDOW: &str = "browser control needs a kagan window";

pub(super) const NO_SESSION: &str = "no browser session; run kg browser open <url> first";

pub(in crate::kagan::browser) const ENDED: &str = "the browser session ended";

pub(super) const IDLE_ENDED: &str = "the browser session ended after 30 idle minutes";

const BAD_URL: &str = "type a web address, such as example.com";

const IDLE: Duration = Duration::from_mins(30);

pub(super) const WAIT: Duration = Duration::from_secs(10);

pub(super) fn typed_url(typed: &str) -> Result<url::Url, OpError> {
    address::page_url(typed).ok_or_else(|| OpError::Invalid(BAD_URL.into()))
}

pub(super) fn require_page(
    kagan: &Entity<Kagan>,
    handle: AnyWindowHandle,
    thread_id: &ThreadId,
    tab: Option<u32>,
    cx: &mut AsyncApp,
) -> Result<Entity<WebPage>, OpError> {
    on_window(kagan, handle, cx, |kagan, window, cx| {
        kagan.require(thread_id, tab, Instant::now(), window, cx)
    })?
}

pub(super) fn on_window<R>(
    kagan: &Entity<Kagan>,
    handle: AnyWindowHandle,
    cx: &mut AsyncApp,
    job: impl FnOnce(&mut Kagan, &mut Window, &mut Context<Kagan>) -> R,
) -> Result<R, OpError> {
    cx.update_window(handle, |_, window, cx| {
        kagan.update(cx, |kagan, cx| job(kagan, window, cx))
    })
    .map_err(|_| OpError::NotFound(ENDED.into()))
}

pub(super) async fn wait_for_load(
    kagan: &Entity<Kagan>,
    handle: AnyWindowHandle,
    page: &Entity<WebPage>,
    cx: &mut AsyncApp,
) {
    let Ok((signal, wait, epoch)) =
        on_window(kagan, handle, cx, |_, _, cx| page.read(cx).loading())
    else {
        return;
    };
    cx.spawn(async move |cx| {
        cx.background_executor().timer(WAIT).await;
        let _ = signal.try_send(epoch); // The waiter may have stopped listening; then there is nothing to signal.
    })
    .detach();
    while let Ok(got) = wait.recv().await {
        if got == epoch {
            return;
        }
    }
}

pub(super) fn touch(
    kagan: &Entity<Kagan>,
    handle: AnyWindowHandle,
    thread_id: &ThreadId,
    page: &Entity<WebPage>,
    cx: &mut AsyncApp,
) -> Result<(), OpError> {
    on_window(kagan, handle, cx, |kagan, _, cx| {
        kagan.touch(thread_id, page, cx)
    })?
}

pub(super) fn target_tab(session: &ThreadBrowser, tab: Option<u32>) -> Result<u32, OpError> {
    let id = tab.unwrap_or_else(|| session.tabs.active_id());
    if session.tabs.index_of(id).is_none() {
        return Err(OpError::NotFound(format!("tab {id} does not exist")));
    }
    Ok(id)
}

pub(super) fn idle(used: Instant, now: Instant) -> bool {
    now.saturating_duration_since(used) > IDLE
}
