use std::collections::{BTreeMap, VecDeque};

use gpui_kit::component::v_flex;
use gpui_kit::{
    AnyElement, App, Context, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, ScrollHandle, SharedString, Styled as _, Subscription, Window, div,
};
use kg_core::{Updater, Workspace};
use kg_domain::{Event, EventKind, PluginId, ThreadId, Timestamp, TurnOutcome, UpdateState};
use kg_plugins::{PluginStrip, StatusItem};

use super::Kagan;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

pub(super) mod log;
mod plugins;
mod summary;

pub(super) const CONTEXT: &str = "ActivityStrip";
// What the log keeps and how many rows it shows before it scrolls.
const KEEP: usize = 100;
pub(super) const VISIBLE: usize = 8;
const ROW: f32 = 28.;
const PLUGIN_ITEM_MAX: f32 = 200.;
const PLUGIN_ITEMS: usize = 4;

/// What happened, as a value: a turn started has no variant, so the log cannot say one happened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum What {
    Finished,
    Stopped,
    NeedsYou,
    Failed(String),
    Installed,
    Command,
    Paused(String),
}

/// Whose row this is: a thread the person can open, or the host's own name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Subject {
    Thread { id: ThreadId, title: String },
    Named(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Entry {
    pub(super) seq: u64,
    pub(super) at: Timestamp,
    pub(super) subject: Subject,
    pub(super) what: What,
}

impl Entry {
    fn thread(&self) -> Option<&ThreadId> {
        match &self.subject {
            Subject::Thread { id, .. } => Some(id),
            Subject::Named(_) => None,
        }
    }

    fn title(&self) -> &str {
        match &self.subject {
            Subject::Thread { title, .. } | Subject::Named(title) => title,
        }
    }
}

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
    entries: VecDeque<Entry>,
    update: Option<SharedString>,
    install: Option<Install>,
    // Where the keyboard was when the log opened, so Escape puts it back.
    back: Option<FocusHandle>,
    scroll: ScrollHandle,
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
            entries: VecDeque::new(),
            update: None,
            install: None,
            back: None,
            scroll: ScrollHandle::new(),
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

    fn push(&mut self, subject: Subject, what: What, at: Timestamp) {
        // One end can arrive as a batch of events with one time: a stop writes `turn.ended`
        // and `stopped`, a failed exit writes `exited` and `failed`. One end, one row.
        if let Some(last) = self.entries.back_mut()
            && last.at == at
            && last.subject == subject
            && let Some(merged) = end_row(&last.what, &what)
        {
            last.what = merged;
            return;
        }
        if self.entries.len() == KEEP {
            self.entries.pop_front();
        }
        let seq = self.next;
        self.next += 1;
        self.entries.push_back(Entry {
            seq,
            at,
            subject,
            what,
        });
    }

    fn thread(&mut self, event: &Event, title: &str) {
        let what = match &event.kind {
            EventKind::TurnEnded {
                outcome: TurnOutcome::Completed,
                ..
            }
            | EventKind::Exited { code: Some(0), .. } => What::Finished,
            EventKind::TurnEnded {
                outcome: TurnOutcome::Interrupted,
                ..
            }
            | EventKind::Stopped => What::Stopped,
            EventKind::TurnEnded {
                outcome: TurnOutcome::Failed,
                error,
            } => What::Failed(error.clone().unwrap_or_else(|| "failed".to_owned())),
            EventKind::Exited {
                code: Some(code), ..
            } => What::Failed(format!("exit {code}")),
            EventKind::Exited {
                signal: Some(signal),
                ..
            } => What::Failed(format!("signal {signal}")),
            EventKind::Failed { error } => {
                What::Failed(error.clone().unwrap_or_else(|| "failed".to_owned()))
            }
            _ => return,
        };
        self.push(
            Subject::Thread {
                id: event.thread_id.clone(),
                title: title.to_owned(),
            },
            what,
            event.at,
        );
    }

    fn needs(&mut self, id: &ThreadId, title: &str, at: Timestamp) {
        self.push(
            Subject::Thread {
                id: id.clone(),
                title: title.to_owned(),
            },
            What::NeedsYou,
            at,
        );
    }

    pub(super) fn automation_paused(&mut self, name: &str, reason: &str, at: Timestamp) {
        self.push(
            Subject::Named(name.to_owned()),
            What::Paused(reason.to_owned()),
            at,
        );
    }

    pub(super) fn plugin_command(&mut self, plugin: &str, at: Timestamp) {
        self.push(Subject::Named(plugin.to_owned()), What::Command, at);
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
        self.update = Some(line.into());
    }

    pub(super) fn installing(&mut self, running: Option<&str>, at: Timestamp) {
        let next = running.map(|source| Install {
            line: format!("Waiting to install {}", install_name(source)).into(),
            source: source.into(),
        });
        if self.install.as_ref().map(|install| &install.line)
            == next.as_ref().map(|install| &install.line)
        {
            return;
        }
        match (self.install.take(), next) {
            (Some(done), None) => {
                let name = done
                    .line
                    .strip_prefix("Waiting to install ")
                    .unwrap_or(done.line.as_ref())
                    .to_owned();
                self.push(Subject::Named(name), What::Installed, at);
            }
            (_, next) => self.install = next,
        }
    }

    fn entries(&self) -> Vec<Entry> {
        self.entries.iter().rev().cloned().collect()
    }

    fn clear(&mut self) {
        self.entries.clear();
    }

    #[cfg(test)]
    fn kept(&self) -> usize {
        self.entries.len()
    }
}

// The one row two end events of the same batch become: the failure keeps its exit code, else
// the newer words win.
fn end_row(old: &What, new: &What) -> Option<What> {
    let end = |what: &What| matches!(what, What::Finished | What::Stopped | What::Failed(_));
    if !end(old) || !end(new) {
        return None;
    }
    let coded = |reason: &str| reason.starts_with("exit ") || reason.starts_with("signal ");
    Some(match (old, new) {
        (What::Failed(before), What::Failed(after)) => {
            let reason = if coded(after) {
                after
            } else if coded(before) {
                before
            } else {
                after
            };
            What::Failed(reason.clone())
        }
        (_, new) => new.clone(),
    })
}

fn install_name(source: &str) -> &str {
    if source.starts_with("git:") {
        return "a plugin";
    }
    let path = std::path::Path::new(source);
    match path.components().count() {
        0 | 1 => source,
        _ => path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("a plugin"),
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

pub(super) fn now() -> Timestamp {
    Timestamp(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| {
                i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
            }),
    )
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
        self.activity.thread(event, &title);
    }

    pub(super) fn saw_needs(&mut self, id: &ThreadId, cx: &App) {
        if self.shown_thread(cx).as_ref() == Some(id) {
            return;
        }
        let title = title_of(id, cx);
        self.activity.needs(id, &title, now());
    }

    pub(super) fn sync_plugin_focus(&mut self, ids: &[PluginId], cx: &mut Context<Self>) {
        self.activity.sync_plugins(ids, cx);
    }

    #[cfg(test)]
    pub(crate) fn activity_focus(&self, part: Part) -> FocusHandle {
        self.activity.focus_of(part)
    }

    pub(super) fn open_log(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.activity.open {
            return;
        }
        self.activity.back = window.focused(cx);
        self.activity.open = true;
        cx.notify();
    }

    pub(super) fn toggle_log(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.activity.open {
            self.close_log(window, cx);
        } else {
            self.open_log(window, cx);
        }
    }

    pub(super) fn close_log(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.activity.open {
            return;
        }
        self.activity.open = false;
        if let Some(back) = self.activity.back.take() {
            window.focus(&back, cx);
        }
        cx.notify();
    }

    pub(super) fn clear_log(&mut self, cx: &mut Context<Self>) {
        self.activity.clear();
        cx.notify();
    }

    pub(super) fn open_activity(
        &mut self,
        id: &ThreadId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_log(window, cx);
        self.open_thread(id, window, cx);
    }

    pub(super) fn activity_strip(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let working = Workspace::global(cx).read(cx).busy_threads(cx);
        let summary: Option<SharedString> = match working {
            0 => None,
            1 => Some("1 working".into()),
            count => Some(format!("{count} working").into()),
        };
        // The door is the count, so the log closes with it rather than float on nothing.
        if summary.is_none() {
            self.activity.open = false;
        }
        let open = self.activity.open();
        let prefs = self.prefs.read(cx);
        let mut plugins: Vec<StatusItem> = if prefs.loaded && prefs.plugin_status {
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
        let pending = window
            .pending_input_keystrokes()
            .map_or_default(<[gpui_kit::Keystroke]>::to_vec);
        let anything = summary.is_some()
            || !plugins.is_empty()
            || self.activity.update.is_some()
            || self.activity.install.is_some()
            || !pending.is_empty();
        if !anything {
            return div().into_any_element();
        }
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
            .child(foot)
            .into_any_element()
    }
}

#[cfg(test)]
#[path = "activity/tests.rs"]
mod tests;

// A source that is a path names itself as "a plugin": a path is data, not a word the foot can read,
// and the whole path is kept for the tooltip.
