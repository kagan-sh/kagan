use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use crate::web;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::kagan::web_panel) enum PageStop {
    Stopped,
    LoadFailed,
    Serve(u16),
}

impl PageStop {
    pub(in crate::kagan::web_panel) fn code(self) -> u32 {
        match self {
            Self::Stopped => 1,
            Self::LoadFailed => 2,
            Self::Serve(status) => u32::from(status) + 3,
        }
    }

    pub(in crate::kagan::web_panel) fn from_code(code: u32) -> Option<Self> {
        match code {
            0 => None,
            1 => Some(Self::Stopped),
            2 => Some(Self::LoadFailed),
            code => Some(Self::Serve(
                u16::try_from(code.saturating_sub(3)).unwrap_or(u16::MAX),
            )),
        }
    }

    pub(in crate::kagan::web_panel) fn note(self) -> &'static str {
        match self {
            Self::Stopped => {
                "The page stopped. Close and reopen the panel, or toggle it in the Plugins list, to try again."
            }
            Self::LoadFailed => {
                "The page could not load. Close and reopen the panel, or reload the plugin in Settings → Plugins, to try again."
            }
            Self::Serve(_) => {
                "The page could not be served. Reload the plugin in Settings → Plugins."
            }
        }
    }

    pub(in crate::kagan::web_panel) fn log(self) -> String {
        match self {
            Self::Stopped => "the page stopped".to_owned(),
            Self::LoadFailed => "the page could not load".to_owned(),
            Self::Serve(status) => format!("the page could not be served ({status})"),
        }
    }
}

#[derive(Clone, Default)]
pub(in crate::kagan::web_panel) struct PageSignal(Arc<AtomicU32>);

impl PageSignal {
    fn set(&self, stop: PageStop) {
        let _ = self
            .0
            .compare_exchange(0, stop.code(), Ordering::SeqCst, Ordering::SeqCst);
    }

    pub(in crate::kagan::web_panel) fn take(&self) -> Option<PageStop> {
        PageStop::from_code(self.0.swap(0, Ordering::SeqCst))
    }
}

pub(super) fn stop_page(
    signals: &PageSignal,
    sender: &async_channel::Sender<PageIpc>,
    stop: PageStop,
) {
    signals.set(stop);
    let _ = sender.try_send(PageIpc::Stop(stop));
}

#[derive(Debug, PartialEq, Eq)]
pub(in crate::kagan::web_panel) enum PageIpc {
    Body(String),
    Stop(PageStop),
}

pub(in crate::kagan::web_panel) fn ipc_channel() -> (
    async_channel::Sender<PageIpc>,
    async_channel::Receiver<PageIpc>,
) {
    async_channel::bounded(web::PAGE_IPC_QUEUE)
}

pub(in crate::kagan::web_panel) fn accept_ipc(
    plugin: &str,
    sender: &async_channel::Sender<PageIpc>,
    uri: &str,
    body: &str,
    mut busy: impl FnMut(String),
) {
    if !web::allows_navigation(plugin, uri) {
        return;
    }
    if body.len() > web::PAGE_BODY_CAP {
        kg_core::log::error(format_args!(
            "the page sent {} bytes; the cap is {}",
            body.len(),
            kg_plugins::MESSAGE_CAP
        ));
        return;
    }
    match sender.try_send(PageIpc::Body(body.to_owned())) {
        Ok(()) | Err(async_channel::TrySendError::Closed(_)) => {}
        Err(async_channel::TrySendError::Full(_)) => match web::busy_reply(body) {
            Some(script) => busy(script),
            None => kg_core::log::error(format_args!(
                "the page message was dropped: the queue is full"
            )),
        },
    }
}

pub(in crate::kagan::web_panel) type BusyReplies = Rc<RefCell<Vec<String>>>;

pub(in crate::kagan::web_panel) fn defer_busy(replies: &BusyReplies, script: String) {
    let mut replies = replies.borrow_mut();
    if replies.len() < web::MAX_PAGE_REQUESTS {
        replies.push(script);
    }
}

pub(in crate::kagan::web_panel) struct PageProtocol {
    pub(in crate::kagan::web_panel) root: std::path::PathBuf,
    pub(in crate::kagan::web_panel) plugin: String,
    pub(in crate::kagan::web_panel) grants: Vec<kg_plugins::ViewGrant>,
    pub(in crate::kagan::web_panel) theme: web::ThemeCss,
    pub(in crate::kagan::web_panel) url: String,
    pub(in crate::kagan::web_panel) sender: async_channel::Sender<PageIpc>,
    pub(in crate::kagan::web_panel) signals: PageSignal,
}

impl PageProtocol {
    pub(in crate::kagan::web_panel) fn respond(
        &self,
        method: &str,
        uri: &str,
    ) -> kg_webview::Response {
        let css = self.theme.get();
        let served = web::serve(&self.root, &self.plugin, method, uri, &self.grants, &css);
        if method == "GET" && uri == self.url && served.status != 200 {
            stop_page(&self.signals, &self.sender, PageStop::Serve(served.status));
        }
        http_response(served)
    }
}

fn http_response(served: crate::web::Served) -> kg_webview::Response {
    kg_webview::Response::new(
        served.status,
        vec![
            ("Content-Type".to_owned(), served.mime.to_owned()),
            ("Content-Security-Policy".to_owned(), served.csp),
            ("Cache-Control".to_owned(), "no-store".to_owned()),
        ],
        served.body,
    )
}
