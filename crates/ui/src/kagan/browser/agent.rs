use crate::kagan::browser::agent::session::{
    ENDED, NEEDS_WINDOW, WAIT, on_window, require_page, target_tab, touch, typed_url, wait_for_load,
};
use crate::ui_driver::png;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use gpui::{AnyWindowHandle, AppContext as _, AsyncApp, Context, Entity, Window};
use kg_domain::{BrowserOp, BrowserView, OpError, OpResult, ThreadId};

use super::snapshot::{INFO, SNAPSHOT, incremental, parse_info, parse_snapshot};
use crate::kagan::browser::state::{Agent, ThreadBrowser};

mod drive;
mod script;
mod tabs;

use crate::kagan::Kagan;
use crate::web_page::WebPage;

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
        BrowserOp::Snapshot {
            diff,
            tab,
            thread_id,
        } => snapshot(&kagan, handle, &thread_id, tab, diff, cx).await,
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
        | BrowserOp::Hover { .. }
        | BrowserOp::Fill { .. }
        | BrowserOp::Type { .. }
        | BrowserOp::Press { .. }
        | BrowserOp::Select { .. }
        | BrowserOp::Scroll { .. }) => act(&kagan, handle, op, cx).await,
        op @ (BrowserOp::Wait { .. } | BrowserOp::Console { .. } | BrowserOp::Eval { .. }) => {
            script::run(&kagan, handle, op, cx).await
        }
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

async fn info_view(
    kagan: &Entity<Kagan>,
    handle: AnyWindowHandle,
    thread_id: &ThreadId,
    page: &Entity<WebPage>,
    cx: &mut AsyncApp,
) -> Result<BrowserView, OpError> {
    let text = crate::kagan::browser::evaluate::evaluate(page, INFO, handle, WAIT, cx).await?;
    let (url, title, _) = parse_info(&text)?;
    on_window(kagan, handle, cx, |kagan, _, cx| {
        kagan.view(thread_id, page, (url, title), cx)
    })?
}

async fn evaluate_snapshot(
    thread_id: &ThreadId,
    page: &Entity<WebPage>,
    handle: AnyWindowHandle,
    cx: &mut AsyncApp,
) -> Result<String, OpError> {
    #[cfg(test)]
    if let Some(reply) = tests::run_fake_page_eval(thread_id, SNAPSHOT, WAIT) {
        return reply;
    }
    #[cfg(not(test))]
    let _ = thread_id;
    crate::kagan::browser::evaluate::evaluate(page, SNAPSHOT, handle, WAIT, cx).await
}

async fn snapshot(
    kagan: &Entity<Kagan>,
    handle: AnyWindowHandle,
    thread_id: &ThreadId,
    tab: Option<u32>,
    diff: bool,
    cx: &mut AsyncApp,
) -> Result<OpResult, OpError> {
    let page = require_page(kagan, handle, thread_id, tab, cx)?;
    let text = evaluate_snapshot(thread_id, &page, handle, cx).await?;
    let snapshot = parse_snapshot(&text)?;
    let answer = on_window(kagan, handle, cx, |kagan, _, cx| {
        let answer = {
            let session = kagan
                .browser
                .sessions
                .get_mut(thread_id)
                .ok_or_else(|| OpError::NotFound(ENDED.into()))?;
            let tab_id = session
                .tabs
                .tab_id_for_page(&page)
                .ok_or_else(|| OpError::NotFound(ENDED.into()))?;
            let previous = session.snapshots.get(&tab_id);
            let answer = if diff {
                incremental(previous, &snapshot)
            } else {
                snapshot.clone()
            };
            session.snapshots.insert(tab_id, snapshot.clone());
            answer
        };
        kagan.touch(thread_id, &page, cx)?;
        Ok::<_, OpError>(answer)
    })??;
    Ok(OpResult::BrowserSnapshot(answer))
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
        kagan.clear_page_state(thread_id, &page);
        kagan.follow_address(page.clone(), cx);
    })?;
    wait_for_load(kagan, handle, &page, cx).await;
    touch(kagan, handle, thread_id, &page, cx)?;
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
            kagan.clear_page_state(thread_id, &page);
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
            kagan.clear_page_state(thread_id, &page);
            kagan.follow_address(page.clone(), cx);
        }
        moved
    })??;
    wait_for_load(kagan, handle, &page, cx).await;
    touch(kagan, handle, thread_id, &page, cx)?;
    Ok(OpResult::Done)
}

enum CaptureTarget {
    View(Entity<kg_webview::WebView>),
    #[cfg(test)]
    Fake(kg_webview::Image),
}

enum ShotPath {
    Explicit(PathBuf),
    Default(PathBuf),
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
    let destination = match path {
        Some(path) => ShotPath::Explicit(path),
        None => ShotPath::Default(
            cx.update(|cx| crate::HostClient::global(cx).data_dir(cx))
                .ok_or_else(|| {
                    OpError::Invalid(
                        "default browser screenshot paths over a remote host are not supported yet"
                            .into(),
                    )
                })?,
        ),
    };
    let image = match target {
        CaptureTarget::View(view) => cx
            .update(|cx| view.read(cx).capture())
            .await
            .map_err(|error| OpError::Failed(error.to_string()))?,
        #[cfg(test)]
        CaptureTarget::Fake(image) => image,
    };
    let thread_id = thread_id.clone();
    let written = cx
        .background_spawn(async move {
            let path = match destination {
                ShotPath::Explicit(path) => path,
                ShotPath::Default(data_dir) => default_path(&data_dir, &thread_id)?,
            };
            png::write_png(&image, &path)?;
            Ok::<PathBuf, OpError>(path)
        })
        .await?;
    Ok(OpResult::Capture {
        path: written.display().to_string(),
        current: true,
    })
}

#[expect(
    clippy::disallowed_methods,
    reason = "desktop client-local browser screenshot folder is created"
)]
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
        kagan.check_driver(thread_id, Instant::now(), window, cx)?;
        kagan.end_agent(Some(thread_id), window, cx);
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
    let thread_id = op.thread();
    let page = require_page(kagan, handle, thread_id, op.tab(), cx)?;
    let action = op
        .action()
        .ok_or_else(|| OpError::Invalid("this browser verb does not act on the page".into()))?;
    let script = super::act::script(&action).map_err(OpError::Invalid)?;
    let text = crate::kagan::browser::evaluate::evaluate(&page, &script, handle, WAIT, cx).await?;
    parse_info(&text)?; // Checks the answer's shape; its value is not used.
    touch(kagan, handle, thread_id, &page, cx)?;
    Ok(OpResult::Done)
}

const REUSES_NATIVE_PAGE: bool = cfg!(target_os = "linux");

fn reuses_existing_page(reuses_native_page: bool, existing: bool) -> bool {
    reuses_native_page && existing
}

fn open_in_session(
    session: &mut ThreadBrowser,
    thread_id: &ThreadId,
    tab: Option<u32>,
    url: &url::Url,
    now: Instant,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) -> Result<Entity<WebPage>, OpError> {
    let active = session.tabs.active_id();
    let id = target_tab(session, tab)?;
    let Some(index) = session.tabs.index_of(id) else {
        return Err(OpError::NotFound(ENDED.into()));
    };
    let page = if session.agent.is_some() {
        let existing = session.tabs.tabs()[index].page.entity_cloned();
        let page = if let Some(page) = existing {
            page.read(cx).arm();
            page.update(cx, |page, cx| page.load_url(url.as_str(), cx));
            page
        } else {
            let page = session
                .agent_page_for(id, url, window, cx)
                .map_err(OpError::Failed)?;
            session.tabs.tabs_mut()[index].page.open(page.clone());
            page
        };
        let tab = &mut session.tabs.tabs_mut()[index];
        url.as_str().clone_into(&mut tab.url);
        tab.note = None;
        tab.passkey_blocked = false;
        if let Some(agent) = &mut session.agent {
            agent.used = now;
            if id == active {
                url.as_str().clone_into(&mut agent.url);
            }
        }
        page
    } else {
        // Linux keeps this WebKitGTK view: replacing it destroys an X11 window GTK still owns. A failed open leaves the person's page where it was.
        session.follow = session.follow.wrapping_add(1);
        let existing = session.tabs.tabs()[index].page.entity_cloned();
        let previous = if reuses_existing_page(REUSES_NATIVE_PAGE, existing.is_some()) {
            if let Some(page) = existing {
                #[cfg(target_os = "linux")]
                page.read(cx).reset_session(cx).map_err(OpError::Failed)?;
                page.read(cx).arm();
            }
            None
        } else {
            session.sync_page(false, cx);
            session.tabs.tabs_mut()[index].page.take()
        };
        let page = match session.agent_page_for(id, url, window, cx) {
            Ok(page) => page,
            Err(error) => {
                session.tabs.tabs_mut()[index].page.restore(previous);
                return Err(OpError::Failed(error));
            }
        };
        {
            let tab = &mut session.tabs.tabs_mut()[index];
            tab.page.open(page.clone());
            url.as_str().clone_into(&mut tab.url);
            tab.note = None;
            tab.passkey_blocked = false;
        }
        session.agent = Some(Agent {
            thread: thread_id.clone(),
            url: session.tabs.active().url.clone(),
            used: now,
        });
        page
    };
    session.snapshots.remove(&id);
    Ok(page)
}

pub(super) mod session;
#[cfg(test)]
mod tests;
