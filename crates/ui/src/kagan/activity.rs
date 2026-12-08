use std::collections::{BTreeMap, VecDeque};

use gpui_kit::component::v_flex;
use gpui_kit::{
    App, Context, FocusHandle, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, Styled as _, Subscription, Window,
};
use kg_core::{Updater, Workspace};
use kg_domain::{Event, EventKind, PluginId, ThreadId, UpdateState};
use kg_plugins::{PluginStrip, StatusItem};

use super::Kagan;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

mod log;
mod plugins;
mod summary;

use log::strip_log;

const KEEP: usize = 100;
const ROWS: u16 = 7;
const ROW: f32 = 20.;
const PLUGIN_ITEM_MAX: f32 = 200.;
const PLUGIN_ITEMS: usize = 4;

pub(super) const CONTEXT: &str = "ActivityStrip";

fn control_focus(cx: &mut App) -> FocusHandle {
    cx.focus_handle().tab_stop(true)
}

/// The strip's own controls. Each keeps one focus handle, so Tab order and focus see the same one.
#[derive(Clone, Copy)]
pub(crate) enum Part {
    Update,
    Install,
    Log,
}

pub(super) struct Strip {
    open: bool,
    update_focus: FocusHandle,
    install_focus: FocusHandle,
    log_focus: FocusHandle,
    plugins: BTreeMap<PluginId, FocusHandle>,
    next: u64,
    lines: VecDeque<(u64, SharedString)>,
    update: Option<SharedString>,
    install: Option<Install>,
}

// The install line and the source it names move together: one value while an install runs.
#[derive(Clone)]
struct Install {
    line: SharedString,
    source: SharedString,
}

impl Strip {
    pub(super) fn new(cx: &mut App) -> Self {
        Self {
            open: false,
            update_focus: control_focus(cx),
            install_focus: control_focus(cx),
            log_focus: control_focus(cx),
            plugins: BTreeMap::new(),
            next: 0,
            lines: VecDeque::new(),
            update: None,
            install: None,
        }
    }

    fn focus_of(&self, part: Part) -> FocusHandle {
        match part {
            Part::Update => &self.update_focus,
            Part::Install => &self.install_focus,
            Part::Log => &self.log_focus,
        }
        .clone()
    }

    fn sync_plugins(&mut self, ids: &[PluginId], cx: &mut App) {
        self.plugins.retain(|id, _| ids.contains(id));
        for id in ids {
            self.plugins
                .entry(id.clone())
                .or_insert_with(|| control_focus(cx));
        }
    }

    fn plugin_focus(&self, id: &PluginId) -> Option<FocusHandle> {
        self.plugins.get(id).cloned()
    }

    fn open(&self) -> bool {
        self.open
    }

    fn say(&mut self, line: String) {
        if self.lines.len() == KEEP {
            self.lines.pop_front();
        }
        self.lines.push_back((self.next, line.into()));
        self.next += 1;
    }

    fn toggle(&mut self) {
        self.open = !self.open;
    }

    fn close(&mut self) {
        self.open = false;
    }

    fn turn(&mut self, event: &Event, title: &str) {
        match event.kind {
            EventKind::TurnStarted => self.say(format!("{title}: turn started")),
            EventKind::TurnEnded { .. } => self.say(format!("{title}: turn ended")),
            _ => {}
        }
    }

    fn needs(&mut self, title: &str) {
        self.say(format!("{title}: needs you"));
    }

    pub(super) fn automation_paused(&mut self, name: &str, reason: &str) {
        self.say(format!("Automation “{name}” paused: {reason}"));
    }

    pub(super) fn plugin_command(&mut self, plugin: &str) {
        self.say(format!("{plugin}: ran a command"));
    }

    pub(super) fn update_state(&mut self, state: &UpdateState) {
        let line = match state {
            UpdateState::Available { version, .. } => format!("kagan {version} is available"),
            UpdateState::Downloading { version } => format!("Downloading kagan {version}…"),
            UpdateState::Ready { version, .. } => format!("kagan {version} is ready to install"),
            _ => return,
        };
        if self.update.as_deref() == Some(line.as_str()) {
            return;
        }
        self.update = Some(line.clone().into());
        self.say(line);
    }

    pub(super) fn installing(&mut self, running: Option<&str>) {
        let next = running.map(|source| Install {
            line: format!("Installing {}", install_word(source)).into(),
            source: source.into(),
        });
        if self.install.as_ref().map(|install| &install.line)
            == next.as_ref().map(|install| &install.line)
        {
            return;
        }
        if let Some(install) = next {
            self.say(install.line.to_string());
            self.install = Some(install);
        } else {
            self.install = None;
        }
    }

    fn tail(&self) -> Vec<(u64, SharedString)> {
        self.lines
            .iter()
            .rev()
            .take(usize::from(ROWS))
            .rev()
            .cloned()
            .collect()
    }

    #[cfg(test)]
    fn kept(&self) -> usize {
        self.lines.len()
    }
}

fn title_of(id: &ThreadId, cx: &App) -> String {
    Workspace::global(cx)
        .read(cx)
        .thread(id)
        .map(|thread| thread.read(cx).record().title.clone())
        .filter(|title| !title.is_empty())
        .unwrap_or_else(|| "Thread".into())
}

pub(super) fn watch(cx: &mut Context<Kagan>) -> Subscription {
    cx.observe(&Updater::global(cx), |this, updater, cx| {
        let state = updater.read(cx).state().clone();
        this.activity.update_state(&state);
        cx.notify();
    })
}

impl Kagan {
    pub(super) fn saw_turn(&mut self, event: &Event, cx: &App) {
        let title = title_of(&event.thread_id, cx);
        self.activity.turn(event, &title);
    }

    pub(super) fn saw_needs(&mut self, id: &ThreadId, cx: &App) {
        if self.shown_thread(cx).as_ref() == Some(id) {
            return;
        }
        let title = title_of(id, cx);
        self.activity.needs(&title);
    }

    pub(super) fn sync_plugin_focus(&mut self, ids: &[PluginId], cx: &mut Context<Self>) {
        self.activity.sync_plugins(ids, cx);
    }

    #[cfg(test)]
    pub(crate) fn activity_focus(&self, part: Part) -> FocusHandle {
        self.activity.focus_of(part)
    }

    pub(super) fn toggle_log(&mut self, cx: &mut Context<Self>) {
        self.activity.toggle();
        cx.notify();
    }

    pub(super) fn close_log(&mut self, cx: &mut Context<Self>) {
        if self.activity.open() {
            self.activity.close();
            cx.notify();
        }
    }

    pub(super) fn activity_strip(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let working = Workspace::global(cx).read(cx).busy_threads(cx);
        let open = self.activity.open();
        let summary: Option<SharedString> = match working {
            0 => None,
            1 => Some("1 working".into()),
            count => Some(format!("{count} working").into()),
        };
        let prefs = self.prefs.read(cx);
        let mut plugins: Vec<StatusItem> = if open && prefs.loaded && prefs.plugin_status {
            PluginStrip::global(cx)
                .map_or_default(|strip| strip.read(cx).items().cloned().collect())
        } else {
            Vec::new()
        };
        let hidden: Vec<String> = plugins
            .split_off(PLUGIN_ITEMS.min(plugins.len()))
            .iter()
            .map(|item| format!("{}: {}", item.title, item.text))
            .collect();
        let log = open.then(|| strip_log(self.activity.tail(), cx));
        let pending = window
            .pending_input_keystrokes()
            .map_or_default(<[gpui_kit::Keystroke]>::to_vec);
        let foot = self.strip_foot(summary, plugins, &hidden, open, &pending, cx);
        v_flex()
            .id("activity-strip")
            .ui_observe_as(Facts {
                role: Role::Unknown,
                name: "Activity strip".into(),
                value: None,
                disabled: false,
                selected: None,
                focus: None,
                hint: None,
            })
            .flex_none()
            .w_full()
            .overflow_hidden()
            .key_context(CONTEXT)
            .children(log)
            .child(foot)
    }
}

#[cfg(test)]
mod tests;

// A source that is a path names itself as "a plugin": a path is data, not a word the foot can read,
// and the whole path is kept for the tooltip.
fn install_word(source: &str) -> &str {
    if source.starts_with("git:")
        || source.contains('/')
        || source.contains('\\')
        || source.starts_with('~')
    {
        "a plugin"
    } else {
        source
    }
}
