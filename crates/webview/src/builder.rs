use std::{fmt, path::PathBuf};

use std::sync::Arc;

use crate::request::{CustomProtocol, IpcRequest, Request, Response};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageLoadEvent {
    Started,
    Finished,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Theme {
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NewWindowResponse {
    Deny,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Allowed {
    Yes,
    No,
}

pub(crate) enum Page {
    Url(String),
    Html(String),
}

pub(crate) struct PageHandlers {
    pub(crate) navigation: Option<Box<dyn Fn(String) -> bool>>,
    pub(crate) new_window: Option<Box<dyn Fn(String) -> NewWindowResponse>>,
    pub(crate) file_dialog: Allowed,
    pub(crate) page_load: Option<Box<dyn Fn(PageLoadEvent, String)>>,
    pub(crate) termination: Option<Box<dyn Fn()>>,
}

pub struct WebViewBuilder {
    pub(crate) page: Option<Page>,
    pub(crate) transparent: bool,
    pub(crate) background_color: Option<[u8; 4]>,
    pub(crate) drag_drop: Allowed,
    pub(crate) incognito: bool,
    pub(crate) data_directory: Option<PathBuf>,
    #[cfg(target_os = "macos")]
    pub(crate) data_store_identifier: Option<[u8; 16]>,
    pub(crate) handlers: PageHandlers,
    pub(crate) initialization_scripts: Vec<String>,
    pub(crate) ipc_handler: Option<Box<dyn Fn(IpcRequest)>>,
    pub(crate) custom_protocol: Option<CustomProtocol>,
    pub(crate) host_key_handler: Option<Box<dyn Fn(gpui::Keystroke) -> bool>>,
}

impl fmt::Debug for WebViewBuilder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (url, html) = match &self.page {
            Some(Page::Url(url)) => (Some(url), None),
            Some(Page::Html(html)) => (None, Some(html.len())),
            None => (None, None),
        };
        f.debug_struct("WebViewBuilder")
            .field("url", &url)
            .field("html", &html)
            .field("transparent", &self.transparent)
            .field("background_color", &self.background_color)
            .field("drag_drop", &self.drag_drop)
            .field("incognito", &self.incognito)
            .field("file_dialog", &self.handlers.file_dialog)
            .field("data_directory", &self.data_directory)
            .field("initialization_scripts", &self.initialization_scripts.len())
            .finish_non_exhaustive()
    }
}

impl Default for WebViewBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl WebViewBuilder {
    #[must_use]
    pub fn new() -> Self {
        Self {
            page: None,
            transparent: false,
            background_color: None,
            drag_drop: Allowed::Yes,
            incognito: false,
            data_directory: None,
            #[cfg(target_os = "macos")]
            data_store_identifier: None,
            handlers: PageHandlers {
                navigation: None,
                new_window: None,
                file_dialog: Allowed::Yes,
                page_load: None,
                termination: None,
            },
            initialization_scripts: Vec::new(),
            ipc_handler: None,
            custom_protocol: None,
            host_key_handler: None,
        }
    }

    #[must_use]
    pub fn with_url(mut self, url: impl Into<String>) -> Self {
        self.page = Some(Page::Url(url.into()));
        self
    }

    #[must_use]
    pub fn with_html(mut self, html: impl Into<String>) -> Self {
        self.page = Some(Page::Html(html.into()));
        self
    }

    #[must_use]
    pub fn with_transparent(mut self, transparent: bool) -> Self {
        self.transparent = transparent;
        self
    }

    #[must_use]
    pub fn with_background_color(mut self, color: [u8; 4]) -> Self {
        self.background_color = Some(color);
        self
    }

    #[must_use]
    pub fn configured_background(&self) -> Option<[u8; 4]> {
        painted_background(self.transparent, self.background_color)
    }

    #[must_use]
    pub fn with_drag_drop(mut self, drag_drop: bool) -> Self {
        self.drag_drop = if drag_drop { Allowed::Yes } else { Allowed::No };
        self
    }

    #[must_use]
    pub fn with_incognito(mut self, incognito: bool) -> Self {
        self.incognito = incognito;
        self
    }

    #[must_use]
    pub fn with_data_directory(mut self, directory: impl Into<PathBuf>) -> Self {
        self.data_directory = Some(directory.into());
        self
    }

    #[cfg(target_os = "macos")]
    #[must_use]
    pub fn with_data_store_identifier(mut self, identifier: [u8; 16]) -> Self {
        self.data_store_identifier = Some(identifier);
        self
    }

    #[must_use]
    pub fn with_navigation_handler(mut self, handler: impl Fn(String) -> bool + 'static) -> Self {
        self.handlers.navigation = Some(Box::new(handler));
        self
    }

    #[must_use]
    pub fn with_file_dialog(mut self, file_dialog: bool) -> Self {
        self.handlers.file_dialog = if file_dialog {
            Allowed::Yes
        } else {
            Allowed::No
        };
        self
    }

    #[must_use]
    pub fn with_initialization_script(mut self, script: impl Into<String>) -> Self {
        self.initialization_scripts.push(script.into());
        self
    }

    #[must_use]
    pub fn with_ipc_handler(mut self, handler: impl Fn(IpcRequest) + 'static) -> Self {
        self.ipc_handler = Some(Box::new(handler));
        self
    }

    #[must_use]
    pub fn with_custom_protocol(
        mut self,
        name: String,
        handler: impl Fn(Request) -> Response + Send + Sync + 'static,
    ) -> Self {
        self.custom_protocol = Some((name, Arc::new(handler)));
        self
    }

    #[must_use]
    pub fn with_new_window_req_handler(
        mut self,
        handler: impl Fn(String) -> NewWindowResponse + 'static,
    ) -> Self {
        self.handlers.new_window = Some(Box::new(handler));
        self
    }

    #[must_use]
    pub fn with_on_page_load_handler(
        mut self,
        handler: impl Fn(PageLoadEvent, String) + 'static,
    ) -> Self {
        self.handlers.page_load = Some(Box::new(handler));
        self
    }

    #[must_use]
    pub fn with_termination_handler(mut self, handler: impl Fn() + 'static) -> Self {
        self.handlers.termination = Some(Box::new(handler));
        self
    }

    #[must_use]
    pub fn with_host_key_handler(
        mut self,
        handler: impl Fn(gpui::Keystroke) -> bool + 'static,
    ) -> Self {
        self.host_key_handler = Some(Box::new(handler));
        self
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn take_host_key_handler(&mut self) -> Option<Box<dyn Fn(gpui::Keystroke) -> bool>> {
        self.host_key_handler.take()
    }
}

pub(crate) fn painted_background(
    transparent: bool,
    background_color: Option<[u8; 4]>,
) -> Option<[u8; 4]> {
    if transparent {
        Some([0, 0, 0, 0])
    } else {
        background_color
    }
}
