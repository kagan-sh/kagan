use std::collections::BTreeMap;

use async_channel::Sender;
use gpui::{
    AnyWindowHandle, App, AppContext as _, Context, Entity, EventEmitter, Global, WindowId,
};
use kg_domain::{DiffSide, PluginId, ProjectId, ThreadId};
use kg_kit::component::ActiveTheme as _;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::area::{to_host, with_app};
use crate::module::{HostError, HostValue};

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

impl std::fmt::Debug for HostUi {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HostUi").finish_non_exhaustive()
    }
}

pub struct HostUi {
    windows: BTreeMap<WindowId, HostContext>,
    front: Option<WindowId>,
    waiting: BTreeMap<PluginId, Vec<Sender<HostValue>>>,
    theme: Option<WorkbenchTheme>,
}

struct HostUiGlobal(Entity<HostUi>);
impl Global for HostUiGlobal {}
impl EventEmitter<HostUiEvent> for HostUi {}

impl HostUi {
    pub(crate) fn init(cx: &mut App) {
        let ui = cx.new(|_| Self {
            windows: BTreeMap::new(),
            front: None,
            waiting: BTreeMap::new(),
            theme: None,
        });
        cx.set_global(HostUiGlobal(ui));
    }

    #[must_use]
    pub fn global(cx: &App) -> Option<Entity<Self>> {
        cx.try_global::<HostUiGlobal>()
            .map(|global| global.0.clone())
    }

    pub fn set_context(
        &mut self,
        window: AnyWindowHandle,
        thread: Option<ThreadId>,
        project: Option<ProjectId>,
        focused: bool,
        follows: &[PluginId],
        cx: &mut Context<Self>,
    ) {
        let id = window.window_id();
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
            theme: if cx.theme().is_dark() {
                "dark"
            } else {
                "light"
            }
            .into(),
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

    pub fn set_theme(&mut self, theme: WorkbenchTheme, cx: &mut Context<Self>) {
        if self.theme.as_ref() == Some(&theme) {
            return;
        }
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
    pub fn targets(&self, window: WindowId) -> bool {
        self.front == Some(window)
    }

    /// The thread and project a window's plugin context names, or `None` when the window is not
    /// known to the host.
    #[cfg(any(test, feature = "test"))]
    #[must_use]
    pub fn window_thread(&self, window: WindowId) -> Option<(Option<ThreadId>, Option<ProjectId>)> {
        self.windows
            .get(&window)
            .map(|context| (context.thread_id.clone(), context.project_id.clone()))
    }

    pub fn remove_window(&mut self, id: WindowId, cx: &mut Context<Self>) {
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
    pub fn deliver(&mut self, window: WindowId, plugin: &PluginId, props: Value) {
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

    #[cfg(any(test, feature = "test"))]
    pub fn push_waiter(&mut self, plugin: PluginId, sender: Sender<HostValue>) {
        self.waiting.entry(plugin).or_default().push(sender);
    }

    pub(crate) fn context_for(&self, plugin: &PluginId) -> HostValue {
        let Some(context) = self.front.and_then(|id| self.windows.get(&id)) else {
            return to_host(serde_json::json!({
                "focused": false,
                "theme": self
                    .theme
                    .as_ref()
                    .map_or("light", |theme| theme.mode.as_str()),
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

pub(crate) use api::{accepted, draft, extend, set_draft};

pub(crate) fn app<R>(
    run: impl FnOnce(Entity<HostUi>, &mut App) -> Result<R, HostError>,
) -> Result<R, HostError> {
    with_app(|cx| {
        let ui = HostUi::global(cx)
            .ok_or_else(|| HostError::new("the plugin UI host is unavailable"))?;
        run(ui, cx)
    })?
}
