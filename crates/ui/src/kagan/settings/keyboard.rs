mod caps;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex};
use std::collections::BTreeMap;

use gpui_kit::{
    AnyElement, App, Context, ElementId, InteractiveElement as _, IntoElement, Keystroke,
    ParentElement as _, Styled as _, Subscription, Window, div,
};
use kg_core::Workspace;
use kg_domain::{
    FIXED_KEYS, Keymap, KeymapAction, KeymapOp, Op, OpError, PluginId, SHORTCUTS, ShortcutGroup,
};
use kg_plugins::{CommandContribution, KeySource, PluginHost};

use super::Kagan;
use super::row::{Group, Row, group, row};
use crate::kagan::keys::chord_for;
use crate::plugins::{Refused, Why, refused};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;
use caps::{keycaps, parse, status, taken};

#[derive(Default)]
pub(in crate::kagan) struct Recorder {
    recording: Option<(String, Subscription)>,
    /// The first key of a chord the person is recording; the next key or a one-second wait ends it.
    first: Option<String>,
    epoch: u64,
    fault: Option<(String, String)>,
    /// A key a refused save wanted, kept so Replace can take it.
    replace: Option<(String, String)>,
}

impl Recorder {
    /// The epoch only grows, so a timer left by an earlier recording cannot end a new one early.
    fn anew(&self, recording: Option<(String, Subscription)>) -> Self {
        Self {
            recording,
            epoch: self.epoch,
            ..Self::default()
        }
    }
}

struct Shortcut {
    target: KeymapAction,
    id: String,
    title: String,
    keys: Vec<Keystroke>,
    /// The person saved a key or removed one; Reset puts the default back.
    overridden: bool,
    /// The fixed key that owns the saved chord, so the row says why that chord is not used.
    fixed: Option<String>,
    /// Other shortcuts whose keys overlap this one in a context that can also be active.
    shadowed: Vec<String>,
}

type Labels = BTreeMap<String, String>;

pub(super) fn groups(kagan: &Kagan, window: &mut Window, cx: &mut Context<Kagan>) -> Vec<Group> {
    let refused = refused(cx);
    let labels = labels(cx);
    let keymap = Workspace::global(cx).read(cx).keymap().clone();
    let warnings = kg_core::keymap_warnings(&keymap, kg_domain::KeyPlatform::host());
    let mut built_in: [Vec<Shortcut>; 5] = std::array::from_fn(|_| Vec::new());
    // Every built-in is listed, even one with no key, so a removed key can be bound again.
    for shortcut in SHORTCUTS {
        let section = match shortcut.settings_group {
            ShortcutGroup::Window => 0,
            ShortcutGroup::Thread => 1,
            ShortcutGroup::NewThread => 2,
            ShortcutGroup::Review => 3,
            ShortcutGroup::SavedPrompts => 4,
        };
        let short = shortcut
            .action
            .rsplit("::")
            .next()
            .unwrap_or(shortcut.action);
        built_in[section].push(Shortcut {
            target: KeymapAction::BuiltIn(shortcut),
            id: short.to_owned(),
            title: shortcut.label.to_owned(),
            keys: parse(&chord_for(
                shortcut.name,
                &keymap,
                kg_domain::KeyPlatform::host(),
            )),
            overridden: keymap.binding(shortcut.name).is_some(),
            fixed: fixed_note(shortcut.name, &keymap),
            shadowed: warnings
                .iter()
                .filter(|(left, right)| left == shortcut.name || right == shortcut.name)
                .map(|(left, right)| {
                    if left == shortcut.name {
                        right.clone()
                    } else {
                        left.clone()
                    }
                })
                .collect(),
        });
    }
    let mut out: Vec<Group> = ["Window", "Thread", "New thread", "Review", "Saved prompts"]
        .into_iter()
        .zip(built_in)
        .enumerate()
        .map(|(at, (title, shortcuts))| {
            let key = format!("shortcuts-{}", title.to_lowercase().replace(' ', "-"));
            let rows = shortcuts
                .iter()
                .map(|shortcut| shortcut_row(kagan, shortcut, &refused, &labels, window, cx))
                .collect();
            shortcut_group(group(key, title, rows), at == 0)
        })
        .collect();
    for (plugin, name, commands) in plugin_commands(cx) {
        let rows = commands
            .into_iter()
            .map(|command| {
                let action = command.action();
                let keys = command
                    .key
                    .as_deref()
                    .filter(|_| !refused.iter().any(|refused| refused.action == action))
                    .map_or_default(parse);
                let shortcut = Shortcut {
                    target: KeymapAction::Plugin {
                        plugin: plugin.clone(),
                        command: command.id.clone(),
                    },
                    id: format!("plugin-{}-{}", plugin.0, command.id),
                    title: command.title.clone(),
                    keys,
                    overridden: command.source == KeySource::Saved,
                    fixed: None,
                    shadowed: Vec::new(),
                };
                shortcut_row(kagan, &shortcut, &refused, &labels, window, cx)
            })
            .collect();
        out.push(shortcut_group(
            group(format!("shortcuts-plugin-{}", plugin.0), name, rows),
            false,
        ));
    }
    if let Some(notice) = super::keymap_file::notice(cx) {
        out.insert(0, notice);
    }
    out.push(super::keymap_file::group(window, cx));
    out
}

fn shortcut_group(mut group: Group, anchored: bool) -> Group {
    group.headed = true;
    group.anchored = anchored;
    group
}

pub(in crate::kagan) fn plugin_commands(
    cx: &App,
) -> Vec<(PluginId, String, Vec<CommandContribution>)> {
    let Some(host) = PluginHost::try_global(cx) else {
        return Vec::new();
    };
    let host = host.read(cx);
    let commands = host.commands();
    host.status()
        .iter()
        .filter(|status| status.enabled)
        .filter_map(|status| {
            let own: Vec<_> = commands
                .iter()
                .filter(|command| command.plugin == status.id)
                .cloned()
                .collect();
            (!own.is_empty()).then(|| (status.id.clone(), status.name.as_str().to_owned(), own))
        })
        .collect()
}

fn labels(cx: &App) -> Labels {
    let built_in = SHORTCUTS
        .iter()
        .map(|shortcut| (shortcut.name.to_owned(), shortcut.label.to_owned()));
    let plugins = plugin_commands(cx)
        .into_iter()
        .flat_map(|(_, name, commands)| {
            commands
                .into_iter()
                .map(move |command| (command.action(), format!("{} in {name}", command.title)))
        });
    built_in.chain(plugins).collect()
}

fn label(labels: &Labels, action: &str) -> String {
    labels
        .get(action)
        .cloned()
        .unwrap_or_else(|| action.to_owned())
}

/// The saved chord the window does not bind, because a fixed key keeps its key in every context.
fn fixed_note(action: &str, keymap: &Keymap) -> Option<String> {
    let platform = kg_domain::KeyPlatform::host();
    let owner = kg_core::fixed_owner(keymap.binding(action)?, platform)?;
    let chord = FIXED_KEYS
        .iter()
        .find(|key| key.name == owner)
        .map_or("", |key| key.chord(platform));
    Some(format!(
        "{} belongs to {owner}, a fixed system key.",
        crate::kagan::controls::keys_text(&parse(chord))
    ))
}

fn shortcut_row(
    kagan: &Kagan,
    shortcut: &Shortcut,
    refused: &[Refused],
    labels: &Labels,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) -> Row {
    let action = shortcut.target.to_string();
    let mut notes: Vec<String> = refused
        .iter()
        .filter(|refused| refused.action == action)
        .map(|refused| match &refused.why {
            Why::Taken(by) => taken(&refused.key, &label(labels, by)),
            Why::Unreadable(error) => {
                format!("{} is not a key kagan can read: {error}.", refused.key)
            }
        })
        .collect();
    // Only the refused row reads in the failed tone; the note an overlap puts on the other row
    // just says why its key is shared.
    let fault = kagan
        .settings
        .keyboard
        .fault
        .as_ref()
        .filter(|(fault, _)| *fault == action)
        .map(|(_, fault)| fault.clone());
    notes.extend(fault.clone());
    if fault.is_none() {
        notes.extend(shortcut.fixed.clone());
    }
    notes.extend(
        refused
            .iter()
            .filter(|refused| matches!(&refused.why, Why::Taken(by) if *by == action))
            .map(|refused| format!("{} also wants this key.", label(labels, &refused.action))),
    );
    if !shortcut.keys.is_empty() && shortcut.fixed.is_none() {
        notes.extend(shortcut.shadowed.iter().map(|other| {
            format!(
                "{} is also {}. The deeper surface wins.",
                crate::kagan::controls::keys_text(&shortcut.keys),
                label(labels, other)
            )
        }));
    }
    let recording = kagan
        .settings
        .keyboard
        .recording
        .as_ref()
        .is_some_and(|(recording, _)| *recording == action);
    let control = controls(kagan, shortcut, &action, recording, window, cx);
    let mut row = row(&shortcut.id, &shortcut.title, &notes.join(" "), control);
    row.keywords = crate::kagan::controls::search_words(&shortcut.keys).into();
    if fault.is_some()
        || shortcut.fixed.is_some()
        || refused.iter().any(|refused| refused.action == action)
    {
        row.note_content = Some(
            div()
                .text_color(cx.theme().danger)
                .child(notes.join(" "))
                .into_any_element(),
        );
    }
    row
}

// One button, Bind, Change or Cancel, keeps its id, so keyboard focus stays on it while it waits.
fn controls(
    kagan: &Kagan,
    shortcut: &Shortcut,
    action: &str,
    recording: bool,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) -> AnyElement {
    let id = &shortcut.id;
    let muted = cx.theme().muted_foreground;
    let waiting = recording && kagan.settings.keyboard.first.is_some();
    let line = h_flex().gap_1().items_center();
    let line = if waiting {
        // Show the key that was captured, not only the wait: the person can see the chord start.
        let first = kagan.settings.keyboard.first.as_deref().unwrap_or_default();
        line.child(keycaps(id, &parse(first))).child(status(
            &format!("{id}-next"),
            "Press the next key",
            "Press the next key…",
            muted,
            cx,
        ))
    } else if recording {
        line.child(status(id, "Press a key", "Press a key…", muted, cx))
    } else if shortcut.keys.is_empty() {
        line.child(status(id, "Not set", "Not set", muted, cx))
    } else {
        line.child(keycaps(id, &shortcut.keys))
    };
    let label = if recording {
        "Cancel"
    } else if shortcut.keys.is_empty() {
        "Bind"
    } else {
        "Change"
    };
    let record = action.to_owned();
    let line = line.child(button(
        id,
        "key",
        label,
        window,
        cx,
        move |this, window, cx| {
            if recording {
                this.settings.keyboard.recording = None;
                cx.notify();
            } else {
                this.begin_shortcut(record.clone(), window, cx);
            }
        },
    ));
    let line = if !recording && !shortcut.keys.is_empty() {
        let action = action.to_owned();
        line.child(button(
            id,
            "remove",
            "Remove",
            window,
            cx,
            move |this, _, cx| {
                this.save_shortcut(action.clone(), None, false, cx);
            },
        ))
    } else {
        line
    };
    let line = if shortcut.overridden && !recording {
        let action = action.to_owned();
        line.child(button(
            id,
            "reset",
            "Reset",
            window,
            cx,
            move |this, _, cx| {
                this.reset_shortcut(action.clone(), cx);
            },
        ))
    } else {
        line
    };
    let replace = kagan
        .settings
        .keyboard
        .replace
        .as_ref()
        .filter(|(fault, _)| fault == action)
        .map(|(_, key)| key.clone());
    let line = if let Some(key) = replace.filter(|_| !recording) {
        let action = action.to_owned();
        line.child(button(
            id,
            "replace",
            "Replace",
            window,
            cx,
            move |this, _, cx| {
                this.save_shortcut(action.clone(), Some(key.clone()), true, cx);
            },
        ))
    } else {
        line
    };
    line.into_any_element()
}

pub(super) fn button(
    id: &str,
    name: &str,
    label: &str,
    window: &mut Window,
    cx: &mut Context<Kagan>,
    act: impl Fn(&mut Kagan, &mut Window, &mut Context<Kagan>) + 'static,
) -> AnyElement {
    let control_id = format!("shortcut-{id}-{name}");
    // Holds the button's own focus, so the page reports where the keyboard is.
    let scope = window
        .use_keyed_state(
            ElementId::Name(format!("{control_id}-focus").into()),
            cx,
            |_, cx| cx.focus_handle(),
        )
        .read(cx)
        .clone();
    div()
        .id(ElementId::Name(control_id.into()))
        .track_focus(&scope)
        .ui_observe_as(Facts {
            focus: Some(scope),
            ..Facts::button(label)
        })
        .child(
            Button::new(ElementId::Name(
                format!("button-shortcut-{id}-{name}").into(),
            ))
            .small()
            .ghost()
            .label(label.to_owned())
            .on_click(cx.listener(move |this, _, window, cx| act(this, window, cx))),
        )
        .into_any_element()
}

impl Kagan {
    // Escape stops without saving. Only this window's keys count: About has its own.
    fn begin_shortcut(&mut self, action: String, window: &mut Window, cx: &mut Context<Self>) {
        let kagan = cx.entity().downgrade();
        let here = window.window_handle();
        let intercept = cx.intercept_keystrokes(move |event, window, cx| {
            if window.window_handle() != here
                || matches!(
                    event.keystroke.key.as_str(),
                    "shift" | "control" | "alt" | "platform" | "function"
                )
            {
                return;
            }
            let key = event.keystroke.clone();
            if kagan
                .update(cx, |this, cx| this.record_key(&key, cx))
                .unwrap_or(false)
            {
                cx.stop_propagation();
            }
        });
        self.settings.keyboard = self.settings.keyboard.anew(Some((action, intercept)));
        cx.notify();
    }

    // A key pressed after Settings closed some other way still reaches the window. The first key
    // waits a second for a second one, so a two-key chord can be recorded.
    fn record_key(&mut self, key: &Keystroke, cx: &mut Context<Self>) -> bool {
        let Some((action, _)) = self.settings.keyboard.recording.as_ref() else {
            return false;
        };
        let action = action.clone();
        cx.notify();
        if !self.in_settings() {
            return false;
        }
        let text = key.unparse(kg_core::host_os());
        if text == "escape" {
            self.recording_off();
            cx.notify();
            return true;
        }
        let Some(first) = self.settings.keyboard.first.take() else {
            self.settings.keyboard.first = Some(text);
            self.settings.keyboard.epoch = self.settings.keyboard.epoch.wrapping_add(1);
            let epoch = self.settings.keyboard.epoch;
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(1))
                    .await;
                _ = this.update(cx, |this, cx| {
                    if this.settings.keyboard.epoch == epoch
                        && this.settings.keyboard.first.is_some()
                    {
                        this.finish_recording(cx);
                    }
                });
            })
            .detach();
            cx.notify();
            return true;
        };
        self.recording_off();
        self.save_shortcut(action, Some(format!("{first} {text}")), false, cx);
        true
    }

    fn finish_recording(&mut self, cx: &mut Context<Self>) {
        let Some((action, _)) = self.settings.keyboard.recording.take() else {
            return;
        };
        let first = self.settings.keyboard.first.take().unwrap_or_default();
        if !first.is_empty() {
            self.save_shortcut(action, Some(first), false, cx);
        }
        cx.notify();
    }

    fn recording_off(&mut self) {
        self.settings.keyboard.recording = None;
        self.settings.keyboard.first = None;
    }

    fn reset_shortcut(&mut self, action: String, cx: &mut Context<Self>) {
        self.settings.keyboard.fault = None;
        self.settings.keyboard.replace = None;
        let task = Workspace::dispatch(
            Op::Keymap(KeymapOp::Set {
                action,
                key: String::new(),
                reset: true,
                replace: false,
            }),
            cx,
        );
        cx.spawn(async move |this, cx| {
            _ = task.await;
            _ = this.update(cx, |_, cx| cx.notify());
        })
        .detach();
    }

    fn save_shortcut(
        &mut self,
        action: String,
        key: Option<String>,
        replace: bool,
        cx: &mut Context<Self>,
    ) {
        let op = match key.clone() {
            Some(key) => KeymapOp::Set {
                action: action.clone(),
                key,
                reset: false,
                replace,
            },
            None => KeymapOp::Remove {
                action: action.clone(),
            },
        };
        self.settings.keyboard.fault = None;
        self.settings.keyboard.replace = None;
        let saved = Workspace::dispatch(Op::Keymap(op), cx);
        cx.spawn(async move |this, cx| {
            let result = saved.await;
            this.update(cx, |this, cx| {
                let message = match result {
                    Err(OpError::Conflict(owner)) => {
                        let chord = key.as_deref().unwrap_or_default();
                        if FIXED_KEYS.iter().any(|key| key.name == owner) {
                            format!(
                                "{} belongs to {owner}, a fixed system key.",
                                crate::kagan::controls::keys_text(&parse(chord))
                            )
                        } else if matches!(
                            KeymapAction::parse(&owner),
                            Ok(KeymapAction::Plugin { .. })
                        ) {
                            format!(
                                "{} is a plugin command. Change or remove its key on its row first.",
                                label(&labels(cx), &owner)
                            )
                        } else {
                            this.settings.keyboard.replace =
                                key.clone().map(|key| (action.clone(), key));
                            taken(chord, &label(&labels(cx), &owner))
                        }
                    }
                    Ok(_) => {
                        cx.notify();
                        return;
                    }
                    Err(error) => error.to_string(),
                };
                this.settings.keyboard.fault = Some((action, message));
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn stop_recording(&mut self) {
        self.settings.keyboard = self.settings.keyboard.anew(None);
    }
}
