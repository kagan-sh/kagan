use std::collections::BTreeMap;
use std::ops::Deref;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use async_channel::Sender;
use kg_domain::{DiffSide, PluginId, ProjectId, ThreadId};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::area::to_host;
use crate::module::HostValue;

mod theme;
use theme::host_theme;
pub use theme::{HostTheme, set_host_theme};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HostWindow(u64);

impl HostWindow {
    #[must_use]
    pub fn new(raw: u64) -> Self {
        Self(raw)
    }

    #[must_use]
    pub fn as_u64(self) -> u64 {
        self.0
    }
}

impl From<u64> for HostWindow {
    fn from(value: u64) -> Self {
        Self(value)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkbenchColors {
    pub bg: String,
    pub sky: String,
    pub surface: String,
    pub sidebar: String,
    pub raised: String,
    pub hover: String,
    pub ink: String,
    pub muted: String,
    pub line: String,
    pub accent: String,
    pub action: String,
    pub action_ink: String,
    pub focus: String,
    pub needs: String,
    pub working: String,
    pub failed: String,
    pub idle: String,
    pub added: String,
    pub selection: String,
    pub input: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkbenchTheme {
    pub id: String,
    pub mode: String,
    pub colors: WorkbenchColors,
    pub css_vars: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostContext {
    #[serde(skip_serializing_if = "Option::is_none")]
    thread_id: Option<ThreadId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    project_id: Option<ProjectId>,
    focused: bool,
    theme: String,
    #[serde(skip)]
    props: BTreeMap<PluginId, Value>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToastAction {
    pub label: String,
    pub command: String,
}

impl std::fmt::Debug for HostUiEvent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name = match self {
            Self::OpenThread { .. } => "OpenThread",
            Self::OpenNewThread { .. } => "OpenNewThread",
            Self::ChatDraft { .. } => "ChatDraft",
            Self::OpenPanel { .. } => "OpenPanel",
            Self::Toast { .. } => "Toast",
            Self::Comment { .. } => "Comment",
            Self::PostPage { .. } => "PostPage",
            Self::LoadPage { .. } => "LoadPage",
        };
        f.write_str(name)
    }
}

#[derive(Clone)]
pub enum HostUiEvent {
    OpenThread {
        id: ThreadId,
        reply: Sender<Result<(), String>>,
    },
    OpenNewThread {
        project: Option<ProjectId>,
        reply: Sender<Result<(), String>>,
    },
    ChatDraft {
        thread: ThreadId,
        text: Option<String>,
        reply: Sender<Result<String, String>>,
    },
    OpenPanel {
        plugin: PluginId,
        panel: String,
        props: Value,
        reply: Sender<Result<(), String>>,
    },
    Toast {
        plugin: PluginId,
        message: String,
        action: Option<ToastAction>,
        reply: Sender<Result<(), String>>,
    },
    Comment {
        plugin: PluginId,
        comment: ReviewComment,
        reply: Sender<Result<(), String>>,
    },
    /// The plugin script asked to deliver JSON to its web panel's page.
    PostPage {
        plugin: PluginId,
        panel: String,
        message: String,
        reply: Sender<Result<(), String>>,
    },
    LoadPage {
        plugin: PluginId,
        panel: String,
        url: Option<String>,
        reply: Sender<Result<(), String>>,
    },
}

/// A note a review plugin adds to the review on screen. The host keeps it with its own notes.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReviewComment {
    pub path: String,
    #[serde(default)]
    pub side: DiffSide,
    pub start: u32,
    pub end: u32,
    pub text: String,
}

pub struct UiCx {
    emitted: Vec<HostUiEvent>,
}

impl std::fmt::Debug for UiCx {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UiCx").finish_non_exhaustive()
    }
}

impl UiCx {
    pub(crate) fn new() -> Self {
        Self {
            emitted: Vec::new(),
        }
    }

    pub fn notify(&mut self) {
        crate::runtime::host::notify_changed();
    }

    pub fn emit(&mut self, event: HostUiEvent) {
        self.emitted.push(event);
    }
}

type EventHook = Arc<dyn Fn(&mut dyn std::any::Any, HostUiEvent) -> bool + Send + Sync>;
type Listener = Arc<dyn Fn(HostUiEvent) + Send + Sync>;

#[derive(Clone)]
pub struct HostUi {
    shared: Arc<Mutex<HostUiState>>,
    listeners: Arc<Mutex<Vec<Listener>>>,
    hook: Arc<Mutex<Option<EventHook>>>,
}

pub struct HostUiRead<'a> {
    guard: MutexGuard<'a, HostUiState>,
}

impl Deref for HostUiRead<'_> {
    type Target = HostUiState;

    fn deref(&self) -> &Self::Target {
        &self.guard
    }
}

impl std::fmt::Debug for HostUi {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HostUi").finish_non_exhaustive()
    }
}

impl std::fmt::Debug for HostUiRead<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HostUiRead").finish_non_exhaustive()
    }
}

impl std::fmt::Debug for HostUiState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HostUiState").finish_non_exhaustive()
    }
}

pub struct HostUiState {
    windows: BTreeMap<HostWindow, HostContext>,
    front: Option<HostWindow>,
    waiting: BTreeMap<PluginId, Vec<Sender<HostValue>>>,
    theme: Option<WorkbenchTheme>,
}

fn registry() -> &'static Mutex<Option<HostUi>> {
    static CURRENT: OnceLock<Mutex<Option<HostUi>>> = OnceLock::new();
    CURRENT.get_or_init(|| Mutex::new(None))
}

impl HostUi {
    fn empty() -> Self {
        Self {
            shared: Arc::new(Mutex::new(HostUiState {
                windows: BTreeMap::new(),
                front: None,
                waiting: BTreeMap::new(),
                theme: None,
            })),
            listeners: Arc::new(Mutex::new(Vec::new())),
            hook: Arc::new(Mutex::new(None)),
        }
    }

    pub(crate) fn init() {
        *kg_process::lock(registry()) = Some(Self::empty());
    }

    #[must_use]
    pub fn global<C: ?Sized>(_cx: &C) -> Option<Self> {
        kg_process::lock(registry()).clone()
    }

    pub fn read<C: ?Sized>(&self, _cx: &C) -> HostUiRead<'_> {
        HostUiRead {
            guard: kg_process::lock(&self.shared),
        }
    }

    pub fn update<C: std::any::Any, R>(
        &self,
        cx: &mut C,
        update: impl FnOnce(&mut HostUiState, &mut UiCx) -> R,
    ) -> R {
        let mut state = kg_process::lock(&self.shared);
        let mut ui = UiCx {
            emitted: Vec::new(),
        };
        let result = update(&mut state, &mut ui);
        let emitted = std::mem::take(&mut ui.emitted);
        drop(state);
        let hook = kg_process::lock(&self.hook).clone();
        for event in emitted {
            if !hook.as_ref().is_some_and(|hook| hook(cx, event.clone())) {
                self.emit(event);
            }
        }
        result
    }

    pub fn on_event(&self, listener: impl Fn(HostUiEvent) + Send + Sync + 'static) {
        kg_process::lock(&self.listeners).push(Arc::new(listener));
    }

    pub fn set_event_hook(
        &self,
        hook: impl Fn(&mut dyn std::any::Any, HostUiEvent) -> bool + Send + Sync + 'static,
    ) {
        *kg_process::lock(&self.hook) = Some(Arc::new(hook));
    }

    pub(crate) fn unload(&self, plugin: &PluginId) {
        kg_process::lock(&self.shared).unload(plugin);
    }

    pub(crate) fn emit(&self, event: HostUiEvent) {
        let listeners: Vec<_> = kg_process::lock(&self.listeners).clone();
        let Some((last, rest)) = listeners.split_last() else {
            return;
        };
        for listener in rest {
            listener(event.clone());
        }
        last(event);
    }
}

impl HostUiState {
    #[must_use]
    pub fn thread_for_window(&self, window: HostWindow) -> Option<ThreadId> {
        self.windows
            .get(&window)
            .and_then(|context| context.thread_id.clone())
    }

    #[must_use]
    pub fn front_thread(&self) -> Option<ThreadId> {
        self.front
            .and_then(|window| self.windows.get(&window))
            .and_then(|context| context.thread_id.clone())
    }

    pub fn set_context(
        &mut self,
        window: HostWindow,
        thread: Option<ThreadId>,
        project: Option<ProjectId>,
        focused: bool,
        follows: &[PluginId],
        cx: &mut UiCx,
    ) {
        let id = window;
        let mut props = self
            .windows
            .get(&id)
            .filter(|current| current.thread_id == thread)
            .map_or_default(|current| current.props.clone());
        if let Some(thread) = thread.as_ref() {
            for plugin in follows {
                let value = props
                    .entry(plugin.clone())
                    .or_insert_with(|| Value::Object(serde_json::Map::new()));
                if let Value::Object(map) = value {
                    map.insert("threadId".into(), Value::String(thread.0.clone()));
                }
            }
        }
        let context = HostContext {
            thread_id: thread,
            project_id: project,
            focused,
            theme: host_theme().mode().into(),
            props,
        };
        if self.windows.get(&id) == Some(&context) {
            return;
        }
        self.windows.insert(id, context);
        if focused || self.front.is_none() {
            self.front = Some(id);
        }
        self.changed();
        cx.notify();
    }

    pub fn set_theme(&mut self, theme: WorkbenchTheme, cx: &mut UiCx) {
        if self.theme.as_ref() == Some(&theme) {
            return;
        }
        set_host_theme(if theme.mode == "dark" {
            HostTheme::Dark
        } else {
            HostTheme::Light
        });
        for context in self.windows.values_mut() {
            context.theme.clone_from(&theme.mode);
        }
        self.theme = Some(theme);
        self.changed();
        cx.notify();
    }

    #[cfg(any(test, feature = "test"))]
    #[must_use]
    pub fn workbench_theme(&self) -> Option<&WorkbenchTheme> {
        self.theme.as_ref()
    }

    #[must_use]
    pub fn targets(&self, window: HostWindow) -> bool {
        self.front == Some(window)
    }

    /// The thread and project a window's plugin context names, or `None` when the window is not
    /// known to the host.
    #[cfg(any(test, feature = "test"))]
    #[must_use]
    pub fn window_thread(
        &self,
        window: HostWindow,
    ) -> Option<(Option<ThreadId>, Option<ProjectId>)> {
        self.windows
            .get(&window)
            .map(|context| (context.thread_id.clone(), context.project_id.clone()))
    }

    pub fn remove_window(&mut self, id: HostWindow, cx: &mut UiCx) {
        self.windows.remove(&id);
        if self.front == Some(id) {
            self.front = self.windows.keys().next().copied();
        }
        self.changed();
        cx.notify();
    }

    pub(crate) fn unload(&mut self, plugin: &PluginId) {
        self.waiting.remove(plugin);
    }

    /// Delivers props to that plugin in `window` and wakes `onContextChanged`. Other plugins
    /// do not see them, and the plugin reads them while that window is in front.
    pub fn deliver(&mut self, window: HostWindow, plugin: &PluginId, props: Value) {
        if let Some(context) = self.windows.get_mut(&window) {
            if props.is_null() {
                context.props.remove(plugin);
            } else {
                context.props.insert(plugin.clone(), props);
            }
        }
        self.changed();
    }

    /// Wakes `onContextChanged` for one plugin, as when the thread list it draws has changed.
    pub fn wake(&mut self, plugin: &PluginId) {
        if let Some(waiters) = self.waiting.remove(plugin) {
            let context = self.context_for(plugin);
            for waiting in waiters {
                // A waiter that went away has nothing to wake.
                let _ = waiting.try_send(context.clone());
            }
        }
    }

    pub fn push_waiter(&mut self, plugin: PluginId, sender: Sender<HostValue>) {
        self.waiting.entry(plugin).or_default().push(sender);
    }

    pub(crate) fn current_theme(&self) -> WorkbenchTheme {
        self.theme.clone().unwrap_or_else(|| WorkbenchTheme {
            mode: host_theme().mode().into(),
            ..WorkbenchTheme::default()
        })
    }

    pub(crate) fn thread_on_screen(&self, id: &str) -> bool {
        self.windows.values().any(|context| {
            context
                .thread_id
                .as_ref()
                .is_some_and(|thread| thread.0 == id)
        })
    }

    #[must_use]
    pub fn context_for(&self, plugin: &PluginId) -> HostValue {
        let Some(context) = self.front.and_then(|id| self.windows.get(&id)) else {
            return to_host(serde_json::json!({
                "focused": false,
                "theme": host_theme().mode(),
            }));
        };
        let mut value = serde_json::to_value(context).unwrap_or(Value::Null);
        if let Some(object) = value.as_object_mut()
            && let Some(props) = context.props.get(plugin)
        {
            object.insert("props".into(), props.clone());
        }
        to_host(value)
    }

    fn changed(&mut self) {
        let waiting = std::mem::take(&mut self.waiting);
        for (plugin, waiters) in waiting {
            let context = self.context_for(&plugin);
            for waiting in waiters {
                // A waiter that went away has nothing to wake.
                let _ = waiting.try_send(context.clone());
            }
        }
    }
}

mod api;

pub(crate) use api::{accepted, draft, emit, extend, set_draft};
