extern crate gpui_kit as gpui;

use std::{fmt, path::PathBuf};

macro_rules! forward_raw_methods {
    () => {
        pub(crate) fn eval(
            &self,
            script: &str,
            callback: Option<Box<dyn FnOnce(String) + Send>>,
        ) -> Result<(), Error> {
            self.raw.eval(script, callback)
        }

        pub(crate) fn url(&self) -> String {
            self.raw.url()
        }

        pub(crate) fn reload(&self) -> Result<(), Error> {
            self.raw.reload()
        }

        pub(crate) fn go_back(&self) -> Result<(), Error> {
            self.raw.go_back()
        }

        pub(crate) fn go_forward(&self) -> Result<(), Error> {
            self.raw.go_forward()
        }

        pub(crate) fn clear_all_browsing_data(&self) -> Result<(), Error> {
            self.raw.clear_all_browsing_data()
        }
    };
}

mod capture;
#[cfg(any(target_os = "macos", target_os = "linux", test))]
mod pending;
mod view;

mod composition;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(target_os = "linux")]
use linux::Platform;
#[cfg(target_os = "macos")]
use macos::Platform;
#[cfg(target_os = "windows")]
use windows::Platform;

pub use capture::{CaptureError, Image, composite};
pub use view::{WebView, WebViewElement};

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    Io(String),
    UnsupportedWindowHandle,
    NotMainThread,
    DataStoreInUse,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(message) => f.write_str(message),
            Self::UnsupportedWindowHandle => f.write_str("unsupported window handle"),
            Self::NotMainThread => f.write_str("the page must be created on the main thread"),
            Self::DataStoreInUse => f.write_str("the data store is in use"),
        }
    }
}

impl std::error::Error for Error {}

impl Error {
    pub(crate) fn io(message: impl fmt::Display) -> Self {
        Self::Io(message.to_string())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageLoadEvent {
    Started,
    Finished,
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

#[derive(Debug)]
pub struct Request {
    method: String,
    uri: String,
}

impl Request {
    #[must_use]
    pub fn method(&self) -> &str {
        &self.method
    }

    #[must_use]
    pub fn uri(&self) -> &str {
        &self.uri
    }

    pub(crate) fn new(method: impl Into<String>, uri: impl Into<String>) -> Self {
        Self {
            method: method.into(),
            uri: uri.into(),
        }
    }
}

#[derive(Debug)]
pub struct IpcRequest {
    uri: String,
    body: String,
}

impl IpcRequest {
    #[must_use]
    pub fn uri(&self) -> &str {
        &self.uri
    }

    #[must_use]
    pub fn into_body(self) -> String {
        self.body
    }

    pub(crate) fn new(uri: impl Into<String>, body: impl Into<String>) -> Self {
        Self {
            uri: uri.into(),
            body: body.into(),
        }
    }
}

#[derive(Debug)]
pub struct Response {
    pub(crate) status: u16,
    pub(crate) headers: Vec<(String, String)>,
    pub(crate) body: Vec<u8>,
}

impl Response {
    #[must_use]
    pub fn new(status: u16, headers: Vec<(String, String)>, body: Vec<u8>) -> Self {
        Self {
            status,
            headers,
            body,
        }
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

pub(crate) type ProtocolHandler = Box<dyn Fn(Request) -> Response + Send + Sync>;
pub(crate) type CustomProtocol = (String, ProtocolHandler);

#[cfg(any(target_os = "macos", target_os = "linux", test))]
pub(crate) fn unshifted_char(key: char) -> char {
    match key {
        '!' => '1',
        '@' => '2',
        '#' => '3',
        '$' => '4',
        '%' => '5',
        '^' => '6',
        '&' => '7',
        '*' => '8',
        '(' => '9',
        ')' => '0',
        '_' => '-',
        '+' => '=',
        '{' => '[',
        '}' => ']',
        '|' => '\\',
        ':' => ';',
        '"' => '\'',
        '<' => ',',
        '>' => '.',
        '?' => '/',
        '~' => '`',
        key if key.is_ascii_uppercase() => key.to_ascii_lowercase(),
        key => key,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Allowed {
    Yes,
    No,
}

pub struct WebViewBuilder {
    url: Option<String>,
    html: Option<String>,
    transparent: bool,
    drag_drop: Allowed,
    incognito: bool,
    data_directory: Option<PathBuf>,
    #[cfg(target_os = "macos")]
    data_store_identifier: Option<[u8; 16]>,
    navigation_handler: Option<Box<dyn Fn(String) -> bool>>,
    file_dialog: Allowed,
    initialization_scripts: Vec<String>,
    ipc_handler: Option<Box<dyn Fn(IpcRequest)>>,
    custom_protocol: Option<CustomProtocol>,
    new_window_handler: Option<Box<dyn Fn(String) -> NewWindowResponse>>,
    page_load_handler: Option<Box<dyn Fn(PageLoadEvent, String)>>,
    termination_handler: Option<Box<dyn Fn()>>,
    host_key_handler: Option<Box<dyn Fn(gpui::Keystroke) -> bool>>,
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
            url: None,
            html: None,
            transparent: false,
            drag_drop: Allowed::Yes,
            incognito: false,
            data_directory: None,
            #[cfg(target_os = "macos")]
            data_store_identifier: None,
            navigation_handler: None,
            file_dialog: Allowed::Yes,
            initialization_scripts: Vec::new(),
            ipc_handler: None,
            custom_protocol: None,
            new_window_handler: None,
            page_load_handler: None,
            termination_handler: None,
            host_key_handler: None,
        }
    }

    #[must_use]
    pub fn with_url(mut self, url: impl Into<String>) -> Self {
        self.url = Some(url.into());
        self
    }

    #[must_use]
    pub fn with_html(mut self, html: impl Into<String>) -> Self {
        self.html = Some(html.into());
        self
    }

    #[must_use]
    pub fn with_transparent(mut self, transparent: bool) -> Self {
        self.transparent = transparent;
        self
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
        self.navigation_handler = Some(Box::new(handler));
        self
    }

    #[must_use]
    pub fn with_file_dialog(mut self, file_dialog: bool) -> Self {
        self.file_dialog = if file_dialog {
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
        self.custom_protocol = Some((name, Box::new(handler)));
        self
    }

    #[must_use]
    pub fn with_new_window_req_handler(
        mut self,
        handler: impl Fn(String) -> NewWindowResponse + 'static,
    ) -> Self {
        self.new_window_handler = Some(Box::new(handler));
        self
    }

    #[must_use]
    pub fn with_on_page_load_handler(
        mut self,
        handler: impl Fn(PageLoadEvent, String) + 'static,
    ) -> Self {
        self.page_load_handler = Some(Box::new(handler));
        self
    }

    #[must_use]
    pub fn with_termination_handler(mut self, handler: impl Fn() + 'static) -> Self {
        self.termination_handler = Some(Box::new(handler));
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

#[cfg(target_os = "macos")]
pub fn remove_data_store(
    identifier: &[u8; 16],
    done: impl FnOnce(Result<(), Error>) + Send + 'static,
) {
    macos::remove_data_store(identifier, done);
}
