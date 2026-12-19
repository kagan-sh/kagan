use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use gpui::{AnyWindowHandle, App, AppContext as _, AsyncApp, Context, Entity, Window};
use kg_domain::{BrowserOp, BrowserView, OpError, OpResult, ThreadId};

use super::Agent;
use super::snapshot::{INFO, SNAPSHOT, parse_info, parse_snapshot};
use super::tab::BrowserTab;

mod tabs;
use crate::kagan::Kagan;
use crate::web_page::WebPage;

const NEEDS_WINDOW: &str = "browser control needs a kagan window";
const NO_SESSION: &str = "no browser session; run kg browser open <url> first";
pub(super) const ENDED: &str = "the browser session ended";
const IDLE_ENDED: &str = "the browser session ended after 30 idle minutes";
const BAD_URL: &str = "type a web address, such as example.com";
const IDLE: Duration = Duration::from_mins(30);
const WAIT: Duration = Duration::from_secs(10);

pub(crate) async fn run(op: BrowserOp, cx: &mut AsyncApp) -> Result<OpResult, OpError> {
    let Some((handle, kagan)) = cx.update(|cx| crate::kagan::front(cx)) else {
        return Err(OpError::Failed(NEEDS_WINDOW.into()));
    };
    match op {
        BrowserOp::Open {
            url,
            tab,
            thread_id,
        } => open(&kagan, handle, &thread_id, tab, &url, cx).await,
        BrowserOp::Status { tab, thread_id } => status(&kagan, handle, &thread_id, tab, cx).await,
        BrowserOp::Snapshot { tab, thread_id } => {
            snapshot(&kagan, handle, &thread_id, tab, cx).await
        }
        BrowserOp::Goto {
            url,
            tab,
            thread_id,
        } => goto(&kagan, handle, &thread_id, tab, &url, cx).await,
        BrowserOp::Back { tab, thread_id } => history(&kagan, handle, &thread_id, tab, true, cx),
        BrowserOp::Forward { tab, thread_id } => {
            history(&kagan, handle, &thread_id, tab, false, cx)
        }
        BrowserOp::Reload { tab, thread_id } => reload(&kagan, handle, &thread_id, tab, cx).await,
        op @ (BrowserOp::Click { .. }
        | BrowserOp::Fill { .. }
        | BrowserOp::Type { .. }
        | BrowserOp::Press { .. }
        | BrowserOp::Select { .. }
        | BrowserOp::Scroll { .. }) => act(&kagan, handle, op, cx).await,
        BrowserOp::Screenshot {
            path,
            tab,
            thread_id,
        } => screenshot(&kagan, handle, &thread_id, tab, path, cx).await,
        BrowserOp::Close { thread_id } => close(&kagan, handle, &thread_id, cx),
        BrowserOp::Tabs { thread_id } => tabs::list(&kagan, handle, &thread_id, cx),
        BrowserOp::TabNew { url, thread_id } => {
            tabs::new(&kagan, handle, &thread_id, url.as_deref(), cx).await
        }
        BrowserOp::TabSelect { tab, thread_id } => {
            tabs::select(&kagan, handle, &thread_id, tab, cx)
        }
        BrowserOp::TabClose { tab, thread_id } => tabs::close(&kagan, handle, &thread_id, tab, cx),
    }
}

fn typed_url(typed: &str) -> Result<url::Url, OpError> {
    super::page_url(typed).ok_or_else(|| OpError::Invalid(BAD_URL.into()))
}

async fn open(
    kagan: &Entity<Kagan>,
    handle: AnyWindowHandle,
    thread_id: &ThreadId,
    tab: Option<u32>,
    typed: &str,
    cx: &mut AsyncApp,
) -> Result<OpResult, OpError> {
    let url = typed_url(typed)?;
    let page = on_window(kagan, handle, cx, |kagan, window, cx| {
        kagan.begin_open(thread_id, tab, &url, Instant::now(), window, cx)
    })??;
    wait_for_load(kagan, handle, &page, cx).await;
    Ok(OpResult::Browser(
        info_view(kagan, handle, thread_id, &page, cx).await?,
    ))
}

async fn status(
    kagan: &Entity<Kagan>,
    handle: AnyWindowHandle,
    thread_id: &ThreadId,
    tab: Option<u32>,
    cx: &mut AsyncApp,
) -> Result<OpResult, OpError> {
    let page = require_page(kagan, handle, thread_id, tab, cx)?;
    Ok(OpResult::Browser(
        info_view(kagan, handle, thread_id, &page, cx).await?,
    ))
}

fn require_page(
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

async fn info_view(
    kagan: &Entity<Kagan>,
    handle: AnyWindowHandle,
    thread_id: &ThreadId,
    page: &Entity<WebPage>,
    cx: &mut AsyncApp,
) -> Result<BrowserView, OpError> {
    let text = super::chrome::evaluate(page, INFO, handle, WAIT, cx).await?;
    let (url, title, _) = parse_info(&text)?;
    on_window(kagan, handle, cx, |kagan, _, cx| {
        kagan.view(thread_id, page, (url, title), cx)
    })?
}

async fn snapshot(
    kagan: &Entity<Kagan>,
    handle: AnyWindowHandle,
    thread_id: &ThreadId,
    tab: Option<u32>,
    cx: &mut AsyncApp,
) -> Result<OpResult, OpError> {
    let page = require_page(kagan, handle, thread_id, tab, cx)?;
    let text = super::chrome::evaluate(&page, SNAPSHOT, handle, WAIT, cx).await?;
    let snapshot = parse_snapshot(&text)?;
    on_window(kagan, handle, cx, |kagan, _, cx| {
        kagan.touch(&page, cx)?;
        Ok::<(), OpError>(())
    })??;
    Ok(OpResult::BrowserSnapshot(snapshot))
}

async fn goto(
    kagan: &Entity<Kagan>,
    handle: AnyWindowHandle,
    thread_id: &ThreadId,
    tab: Option<u32>,
    typed: &str,
    cx: &mut AsyncApp,
) -> Result<OpResult, OpError> {
    let url = typed_url(typed)?;
    let page = require_page(kagan, handle, thread_id, tab, cx)?;
    let url = url.as_str().to_owned();
    on_window(kagan, handle, cx, |kagan, _, cx| {
        page.read(cx).arm();
        page.update(cx, |page, cx| page.load_url(&url, cx));
        kagan.clear_page_state(&page);
        kagan.follow_address(page.clone(), cx);
    })?;
    wait_for_load(kagan, handle, &page, cx).await;
    touch(kagan, handle, &page, cx)?;
    Ok(OpResult::Done)
}

fn history(
    kagan: &Entity<Kagan>,
    handle: AnyWindowHandle,
    thread_id: &ThreadId,
    tab: Option<u32>,
    back: bool,
    cx: &mut AsyncApp,
) -> Result<OpResult, OpError> {
    let page = require_page(kagan, handle, thread_id, tab, cx)?;
    on_window(kagan, handle, cx, |kagan, _, cx| {
        page.read(cx).arm();
        let moved = if back {
            page.update(cx, |page, cx| page.back(cx))
        } else {
            page.update(cx, |page, cx| page.forward(cx))
        };
        if moved.is_ok() {
            kagan.clear_page_state(&page);
            kagan.follow_address(page.clone(), cx);
        }
        moved.map_err(OpError::Failed)
    })??;
    Ok(OpResult::Done)
}

async fn reload(
    kagan: &Entity<Kagan>,
    handle: AnyWindowHandle,
    thread_id: &ThreadId,
    tab: Option<u32>,
    cx: &mut AsyncApp,
) -> Result<OpResult, OpError> {
    let page = require_page(kagan, handle, thread_id, tab, cx)?;
    on_window(kagan, handle, cx, |kagan, _, cx| {
        page.read(cx).arm();
        let moved = page.read(cx).reload(cx).map_err(OpError::Failed);
        if moved.is_ok() {
            kagan.clear_page_state(&page);
            kagan.follow_address(page.clone(), cx);
        }
        moved
    })??;
    wait_for_load(kagan, handle, &page, cx).await;
    touch(kagan, handle, &page, cx)?;
    Ok(OpResult::Done)
}

enum CaptureTarget {
    View(Entity<kg_webview::WebView>),
    #[cfg(test)]
    Fake(kg_webview::Image),
}

async fn screenshot(
    kagan: &Entity<Kagan>,
    handle: AnyWindowHandle,
    thread_id: &ThreadId,
    tab: Option<u32>,
    path: Option<PathBuf>,
    cx: &mut AsyncApp,
) -> Result<OpResult, OpError> {
    cx.update_window(handle, |_, window, cx| {
        crate::ui_dispatch::render_frame(window, cx);
    })
    .map_err(|_| OpError::NotFound(ENDED.into()))?;
    let target = on_window(kagan, handle, cx, |kagan, window, cx| {
        kagan.capture_target(thread_id, tab, Instant::now(), window, cx)
    })??;
    let image = match target {
        CaptureTarget::View(view) => cx
            .update(|cx| view.read(cx).capture())
            .await
            .map_err(|error| OpError::Failed(error.to_string()))?,
        #[cfg(test)]
        CaptureTarget::Fake(image) => image,
    };
    let data_dir = cx.update(|cx| {
        kg_core::Workspace::global(cx)
            .read(cx)
            .data_dir()
            .to_owned()
    });
    let thread_id = thread_id.clone();
    let written = cx
        .background_spawn(async move {
            let path = match path {
                Some(path) => path,
                None => default_path(&data_dir, &thread_id)?,
            };
            crate::ui_driver::write_png(&image, &path)?;
            Ok::<PathBuf, OpError>(path)
        })
        .await?;
    Ok(OpResult::Capture {
        path: written.display().to_string(),
        current: true,
    })
}

fn default_path(data_dir: &Path, thread_id: &ThreadId) -> Result<PathBuf, OpError> {
    let dir = data_dir.join("screenshots");
    std::fs::create_dir_all(&dir)?;
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_millis());
    let stem = format!("browser-{}-{millis}", thread_id.0);
    for index in 1..50 {
        let name = if index == 1 {
            format!("{stem}.png")
        } else {
            format!("{stem}-{index}.png")
        };
        let path = dir.join(name);
        if !path.exists() {
            return Ok(path);
        }
    }
    Err(OpError::Failed(
        "could not choose a screenshot file name".into(),
    ))
}

fn close(
    kagan: &Entity<Kagan>,
    handle: AnyWindowHandle,
    thread_id: &ThreadId,
    cx: &mut AsyncApp,
) -> Result<OpResult, OpError> {
    on_window(kagan, handle, cx, |kagan, window, cx| {
        kagan.require(thread_id, None, Instant::now(), window, cx)?;
        kagan.end_agent(window, cx);
        kagan.sync_browser(cx);
        cx.notify();
        Ok::<(), OpError>(())
    })??;
    Ok(OpResult::Done)
}

async fn act(
    kagan: &Entity<Kagan>,
    handle: AnyWindowHandle,
    op: BrowserOp,
    cx: &mut AsyncApp,
) -> Result<OpResult, OpError> {
    let page = require_page(kagan, handle, op.thread(), op.tab(), cx)?;
    let action = op
        .action()
        .ok_or_else(|| OpError::Invalid("this browser verb does not act on the page".into()))?;
    let script = super::act::script(&action).map_err(OpError::Invalid)?;
    let text = super::chrome::evaluate(&page, &script, handle, WAIT, cx).await?;
    parse_info(&text)?; // Checks the answer's shape; its value is not used.
    touch(kagan, handle, &page, cx)?;
    Ok(OpResult::Done)
}

fn on_window<R>(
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

async fn wait_for_load(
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

fn touch(
    kagan: &Entity<Kagan>,
    handle: AnyWindowHandle,
    page: &Entity<WebPage>,
    cx: &mut AsyncApp,
) -> Result<(), OpError> {
    on_window(kagan, handle, cx, |kagan, _, cx| kagan.touch(page, cx))?
}

impl Kagan {
    fn check_driver(
        &mut self,
        thread_id: &ThreadId,
        now: Instant,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), OpError> {
        if self
            .browser
            .agent
            .as_ref()
            .is_some_and(|agent| agent.thread == *thread_id && idle(agent.used, now))
        {
            self.end_agent(window, cx);
            self.sync_browser(cx);
            cx.notify();
            return Err(OpError::NotFound(IDLE_ENDED.into()));
        }
        let Some(agent) = &self.browser.agent else {
            return Err(OpError::NotFound(NO_SESSION.into()));
        };
        if !owns(&agent.thread, thread_id) {
            return Err(OpError::Invalid(self.owner_refusal(&agent.thread, cx)));
        }
        Ok(())
    }

    fn target_tab(&self, tab: Option<u32>) -> Result<u32, OpError> {
        let id = tab.unwrap_or_else(|| self.browser.tabs.active_id());
        if self.browser.tabs.index_of(id).is_none() {
            return Err(OpError::NotFound(format!("tab {id} does not exist")));
        }
        Ok(id)
    }

    fn require(
        &mut self,
        thread_id: &ThreadId,
        tab: Option<u32>,
        now: Instant,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Entity<WebPage>, OpError> {
        self.check_driver(thread_id, now, window, cx)?;
        let id = self.target_tab(tab)?;
        let page = self
            .browser
            .tabs
            .find(id)
            .and_then(BrowserTab::page_cloned)
            .ok_or_else(|| OpError::NotFound(ENDED.into()))?;
        if let Some(agent) = &mut self.browser.agent {
            agent.tab = id;
        }
        Ok(page)
    }

    fn capture_target(
        &mut self,
        thread_id: &ThreadId,
        tab: Option<u32>,
        now: Instant,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<CaptureTarget, OpError> {
        self.check_driver(thread_id, now, window, cx)?;
        let id = self.target_tab(tab)?;
        if let Some(agent) = &mut self.browser.agent {
            agent.tab = id;
        }
        #[cfg(test)]
        if let Some(image) = tests::take_fake_page_capture(thread_id) {
            if let Some(agent) = &mut self.browser.agent {
                agent.used = now;
            }
            return Ok(CaptureTarget::Fake(image));
        }
        let page = self
            .browser
            .tabs
            .find(id)
            .and_then(BrowserTab::page_cloned)
            .ok_or_else(|| OpError::NotFound(ENDED.into()))?;
        self.touch(&page, cx)?;
        Ok(CaptureTarget::View(page.read(cx).view().clone()))
    }

    fn begin_open(
        &mut self,
        thread_id: &ThreadId,
        tab: Option<u32>,
        url: &url::Url,
        now: Instant,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Entity<WebPage>, OpError> {
        if let Some(owner) = self
            .browser
            .agent
            .as_ref()
            .map(|agent| agent.thread.clone())
        {
            if !owns(&owner, thread_id) {
                return Err(OpError::Invalid(self.owner_refusal(&owner, cx)));
            }
            if self
                .browser
                .agent
                .as_ref()
                .is_some_and(|agent| idle(agent.used, now))
            {
                self.end_agent(window, cx);
                self.sync_browser(cx);
                cx.notify();
                return Err(OpError::NotFound(IDLE_ENDED.into()));
            }
        }
        let id = self.target_tab(tab)?;
        let Some(index) = self.browser.tabs.index_of(id) else {
            return Err(OpError::NotFound(ENDED.into()));
        };
        let page = if self.browser.agent.is_some() {
            let existing = self.browser.tabs.tabs()[index].page.entity_cloned();
            let page = if let Some(page) = existing {
                page.read(cx).arm();
                page.update(cx, |page, cx| page.load_url(url.as_str(), cx));
                page
            } else {
                let page = self
                    .browser
                    .page_for(id, url, window, cx)
                    .map_err(OpError::Failed)?;
                self.browser.tabs.tabs_mut()[index].page.open(page.clone());
                page
            };
            let tab = &mut self.browser.tabs.tabs_mut()[index];
            url.as_str().clone_into(&mut tab.url);
            tab.note = None;
            tab.passkey_blocked = false;
            if let Some(agent) = &mut self.browser.agent {
                agent.used = now;
                agent.tab = id;
                url.as_str().clone_into(&mut agent.url);
            }
            page
        } else {
            // Linux keeps this WebKitGTK view: replacing it destroys an X11 window GTK still owns. A failed open leaves the person's page where it was.
            self.browser.follow = self.browser.follow.wrapping_add(1);
            #[cfg(target_os = "linux")]
            if let Some(page) = self.browser.tabs.tabs()[index].page.entity() {
                page.read(cx).arm();
            }
            #[cfg(not(target_os = "linux"))]
            self.browser.sync_page(false, cx);
            #[cfg(not(target_os = "linux"))]
            let previous = self.browser.tabs.tabs_mut()[index].page.take();
            #[cfg(target_os = "linux")]
            let previous = None;
            let page = match self.browser.page_for(id, url, window, cx) {
                Ok(page) => page,
                Err(error) => {
                    self.browser.tabs.tabs_mut()[index].page.restore(previous);
                    return Err(OpError::Failed(error));
                }
            };
            #[cfg(target_os = "windows")]
            if let Err(error) = page.read(cx).quiet_dialogs(cx) {
                self.browser.tabs.tabs_mut()[index].page.restore(previous);
                return Err(OpError::Failed(error));
            }
            {
                let tab = &mut self.browser.tabs.tabs_mut()[index];
                tab.page.open(page.clone());
                url.as_str().clone_into(&mut tab.url);
                tab.note = None;
                tab.passkey_blocked = false;
            }
            self.browser.agent = Some(Agent {
                thread: thread_id.clone(),
                url: url.as_str().to_owned(),
                used: now,
                tab: id,
            });
            page
        };
        self.show_browser_for(thread_id, window, cx);
        self.follow_address(page.clone(), cx);
        self.sync_browser(cx);
        cx.notify();
        Ok(page)
    }

    fn view(
        &mut self,
        thread_id: &ThreadId,
        page: &Entity<WebPage>,
        (url, title): (String, String),
        cx: &mut Context<Self>,
    ) -> Result<BrowserView, OpError> {
        let Some(agent) = &self.browser.agent else {
            return Err(OpError::NotFound(ENDED.into()));
        };
        if !owns(&agent.thread, thread_id) {
            return Err(OpError::Invalid(self.owner_refusal(&agent.thread, cx)));
        }
        let Some(tab_id) = self.browser.tabs.tab_id_for_page(page) else {
            return Err(OpError::NotFound(ENDED.into()));
        };
        let thread = self
            .record(thread_id, cx)
            .map_or_else(|| thread_id.to_string(), |thread| thread.title.clone());
        let shown = self.browser_drawn(cx) && self.browser.displayed_tab_id() == tab_id;
        if let Some(agent) = &mut self.browser.agent {
            agent.url.clone_from(&url);
            agent.used = Instant::now();
            agent.tab = tab_id;
        }
        if !url.is_empty()
            && let Some(tab) = self.browser.tabs.find_mut(tab_id)
        {
            tab.url.clone_from(&url);
        }
        Ok(BrowserView {
            thread_id: thread_id.clone(),
            thread,
            url,
            title,
            shown,
        })
    }

    fn touch(&mut self, page: &Entity<WebPage>, cx: &App) -> Result<(), OpError> {
        let Some(tab_id) = self.browser.tabs.tab_id_for_page(page) else {
            return Err(OpError::NotFound(ENDED.into()));
        };
        let Some(agent) = &mut self.browser.agent else {
            return Err(OpError::NotFound(ENDED.into()));
        };
        let url = page.read(cx).url(cx);
        agent.url.clone_from(&url);
        agent.used = Instant::now();
        agent.tab = tab_id;
        if !url.is_empty()
            && let Some(tab) = self.browser.tabs.find_mut(tab_id)
        {
            tab.url = url;
        }
        Ok(())
    }

    fn clear_page_state(&mut self, page: &Entity<WebPage>) {
        if let Some(index) = self.browser.tabs.index_of_page(page) {
            let tab = &mut self.browser.tabs.tabs_mut()[index];
            tab.passkey_blocked = false;
            tab.note = None;
        }
    }

    pub(super) fn end_agent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(agent) = self.browser.agent.take() else {
            return;
        };
        self.browser.tabs.select(agent.tab);
        let url = self
            .browser
            .tabs
            .find(agent.tab)
            .map(|tab| tab.url.clone())
            .filter(|url| !url.is_empty())
            .unwrap_or(agent.url);
        self.browser.address.update(cx, |address, cx| {
            address.set_value(url, window, cx);
        });
    }

    pub(super) fn show_browser_for(
        &mut self,
        thread_id: &ThreadId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.shown_thread(cx).as_ref() == Some(thread_id) {
            self.tabs.browser = true;
            self.select_right_tab(crate::kagan::right::Tab::Browser, cx);
            self.show_right_quiet(window, cx);
        }
    }

    fn owner_refusal(&self, owner: &ThreadId, cx: &App) -> String {
        let owner = self
            .record(owner, cx)
            .map_or_else(|| owner.to_string(), |thread| thread.title.clone());
        format!("thread {owner} is driving the browser; close it with kg browser close")
    }

    fn show_right_quiet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.right_drawn() {
            return;
        }
        if self.screen.review().is_none() && self.room_panes(self.layout.left_open, true).right {
            self.force_sidebar(false, true, window, cx);
        } else {
            self.open_overlay(
                crate::kagan::screen::Side::Right,
                crate::kagan::screen::Activation::Quiet,
                window,
                cx,
            );
        }
    }
}

fn owns(owner: &ThreadId, caller: &ThreadId) -> bool {
    owner == caller
}

fn idle(used: Instant, now: Instant) -> bool {
    now.saturating_duration_since(used) > IDLE
}

#[cfg(test)]
mod tests;
