mod caps;
mod menu;
mod note;
mod record;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::ContextMenuExt as _;
use gpui_kit::component::{Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, FocusHandle, InteractiveElement as _, IntoElement,
    Keystroke, ParentElement as _, Role, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window, div, px,
};
use kg_core::Workspace;
use kg_domain::{FIXED_KEYS, Keymap, KeymapAction, PluginId, SHORTCUTS, ShortcutGroup};
use kg_plugins::{CommandContribution, KeySource, PluginHost};
use std::collections::BTreeMap;

use super::row::{Group, Row, group, row};
use super::{ActivateItem, ITEM, Kagan};
use crate::design::{Keycap, Ring, keycaps};
use crate::kagan::controls::{keys_text, search_words};
use crate::kagan::keys::chord_for;
use crate::plugins::{Refused, refused};
use crate::theme::{SpaceStep, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;
use caps::{caps, parse};
use menu::{RowMenu, menu_button};
use note::{note_for, note_line};
pub(in crate::kagan) use record::Recorder;

/// What a row says when no key is set.
const NOT_SET: &str = "Not set";

/// A key the person is recording on one row: none, its first, or the second after the first.
#[derive(Clone, Copy)]
enum Recording<'a> {
    Off,
    Start,
    Next(&'a str),
}

impl Recording<'_> {
    fn is_off(&self) -> bool {
        matches!(self, Self::Off)
    }
}

/// What a key map op asks for: a new key, no key, or a key another command holds.
enum Save {
    Key(String),
    Remove,
    /// Take the key another command holds, and free that command.
    Take {
        key: String,
        owner: String,
    },
}

struct Shortcut {
    target: KeymapAction,
    id: String,
    title: String,
    keys: Vec<Keystroke>,
    /// The key differs from the default, so the row offers Reset and the Changed filter lists it.
    changed: bool,
    /// The fixed key that owns the saved chord, so the row says why that chord is not used.
    fixed: Option<String>,
    /// Other shortcuts whose keys overlap this one in a context that can also be active.
    shadowed: Vec<String>,
}

type Labels = BTreeMap<String, String>;

const TITLES: [&str; 5] = ["Window", "Thread", "New thread", "Review", "Saved prompts"];

/// What the page lists: the search's words, and whether only the keys the person changed count.
struct Showing {
    query: String,
    changed_only: bool,
}

pub(super) fn groups(kagan: &Kagan, window: &mut Window, cx: &mut Context<Kagan>) -> Vec<Group> {
    let refused = refused(cx);
    let labels = labels(cx);
    let keymap = Workspace::global(cx).read(cx).keymap().clone();
    let showing = Showing {
        query: kagan
            .settings
            .shortcuts
            .read(cx)
            .value()
            .trim()
            .to_lowercase(),
        changed_only: kagan.settings.shortcuts_filter.read(cx).changed,
    };
    let mut out = built_in_groups(kagan, &keymap, &refused, &labels, &showing, window, cx);
    out.extend(plugin_groups(
        kagan, &refused, &labels, &showing, window, cx,
    ));
    if out.is_empty() {
        let said = if showing.query.is_empty() {
            "No shortcut is changed."
        } else {
            "No shortcut matches."
        };
        out.push(group(
            "shortcuts-none",
            "",
            vec![row("shortcuts-none", "", said, div().into_any_element())],
        ));
    }
    if let Some(notice) = super::keymap_file::notice(cx) {
        out.insert(0, notice);
    }
    out.push(super::keymap_file::group(window, cx));
    out
}

fn built_in_groups(
    kagan: &Kagan,
    keymap: &Keymap,
    refused: &[Refused],
    labels: &Labels,
    showing: &Showing,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) -> Vec<Group> {
    let warnings = kg_core::keymap_warnings(keymap, kg_domain::KeyPlatform::host());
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
        let fixed = fixed_note(shortcut.name, keymap);
        built_in[section].push(Shortcut {
            target: KeymapAction::BuiltIn(shortcut),
            id: short.to_owned(),
            title: shortcut.label.to_owned(),
            keys: parse(&chord_for(
                shortcut.name,
                keymap,
                kg_domain::KeyPlatform::host(),
            )),
            changed: changed(shortcut.name, keymap) || fixed.is_some(),
            fixed,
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
    let mut out: Vec<Group> = Vec::new();
    for (title, shortcuts) in TITLES.into_iter().zip(built_in) {
        let key = format!("shortcuts-{}", title.to_lowercase().replace(' ', "-"));
        let rows = rows_of(kagan, &shortcuts, refused, labels, showing, window, cx);
        if rows.is_empty() {
            continue;
        }
        // The first group the page draws is the one a search result scrolls to.
        let anchored = out.is_empty();
        out.push(shortcut_group(group(key, title, rows), anchored));
    }
    out
}

fn plugin_groups(
    kagan: &Kagan,
    refused: &[Refused],
    labels: &Labels,
    showing: &Showing,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) -> Vec<Group> {
    let mut out = Vec::new();
    for (plugin, name, commands) in plugin_commands(cx) {
        let shortcuts: Vec<Shortcut> = commands
            .into_iter()
            .map(|command| {
                let action = command.action();
                let keys = command
                    .key
                    .as_deref()
                    .filter(|_| !refused.iter().any(|refused| refused.action == action))
                    .map_or_default(parse);
                Shortcut {
                    target: KeymapAction::Plugin {
                        plugin: plugin.clone(),
                        command: command.id.clone(),
                    },
                    id: format!("plugin-{}-{}", plugin.0, command.id),
                    title: command.title.clone(),
                    keys,
                    // A plugin's manifest key is not on the contribution, so a saved key counts as
                    // a change, as decision 415 says.
                    changed: command.source == KeySource::Saved,
                    fixed: None,
                    shadowed: Vec::new(),
                }
            })
            .collect();
        let rows = rows_of(kagan, &shortcuts, refused, labels, showing, window, cx);
        if rows.is_empty() {
            continue;
        }
        out.push(shortcut_group(
            group(format!("shortcuts-plugin-{}", plugin.0), name, rows),
            false,
        ));
    }
    out
}

fn rows_of(
    kagan: &Kagan,
    shortcuts: &[Shortcut],
    refused: &[Refused],
    labels: &Labels,
    showing: &Showing,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) -> Vec<Row> {
    let changed_only = showing.changed_only;
    shortcuts
        .iter()
        .filter(|shortcut| !changed_only || shortcut.changed)
        .map(|shortcut| shortcut_row(kagan, shortcut, refused, labels, window, cx))
        .filter(|row| row.matches(&showing.query))
        .collect()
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
        keys_text(&parse(chord))
    ))
}

/// Whether the row reads as changed: a saved chord that is not the default, a removed key, or one
/// the person saved that a fixed key owns. A chord saved exactly as the default is no change.
fn changed(name: &str, keymap: &Keymap) -> bool {
    let platform = kg_domain::KeyPlatform::host();
    keymap.binding(name).is_some()
        && parse(&chord_for(name, keymap, platform))
            != parse(&kg_domain::default_chord(name, platform).unwrap_or_default())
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
    let recording = match kagan.settings.keyboard.recording.as_ref() {
        Some((held, _)) if *held == action => match kagan.settings.keyboard.first.as_deref() {
            Some(first) => Recording::Next(first),
            None => Recording::Start,
        },
        _ => Recording::Off,
    };
    let focus = crate::kagan::tab_stop(window, cx, format!("shortcut-{}-focus", shortcut.id));
    let line = note_for(kagan, shortcut, recording, refused, labels);
    let menu = RowMenu {
        id: shortcut.id.clone(),
        action: action.clone(),
        reset: line.reset,
        remove: line.remove,
        kagan: cx.entity().downgrade(),
    };
    let held = focus.is_focused(window) && window.last_input_was_keyboard();
    let take = line.take.as_ref().map(|(key, _)| key.as_str());
    let control = keys_control(shortcut, recording, take, held, &focus, &menu, cx);
    let mut row = row(&shortcut.id, &shortcut.title, &line.text, control);
    row.line = super::row::Line::Key;
    row.keywords = search_words(&shortcut.keys).into();
    row.title_tip = matches!(shortcut.target, KeymapAction::Plugin { .. })
        .then(|| SharedString::from(shortcut.title.clone()));
    // The row's menu draws only while its keys hold the keyboard or the pointer is on the row, as
    // decision 415 has it; the fixed slot still reserves its place, so the keys never move.
    row.trailing = (line.reset || line.remove).then(|| {
        div()
            .id(ElementId::Name(
                format!("shortcut-{}-menu-slot", shortcut.id).into(),
            ))
            .flex_shrink_0()
            .ui_container()
            .when(!focus.is_focused(window), gpui_kit::Styled::invisible)
            .group_hover("shortcut-row", gpui_kit::Styled::visible)
            .child(menu_button(&menu))
            .into_any_element()
    });
    row.note_content = (!line.text.is_empty()).then(|| {
        note_line(
            &format!("setting-row-{}-note", shortcut.id),
            &action,
            line,
            window,
            cx,
        )
    });
    row
}

fn keys_control(
    shortcut: &Shortcut,
    recording: Recording<'_>,
    take: Option<&str>,
    held: bool,
    focus: &FocusHandle,
    menu: &RowMenu,
    cx: &mut Context<Kagan>,
) -> AnyElement {
    let id = &shortcut.id;
    let ring = if held || !recording.is_off() || take.is_some() {
        Ring::On
    } else {
        Ring::Off
    };
    // A key another command holds draws in the waiting look, so the person sees the key that Use
    // anyway hands to this row.
    let caps = match (recording, take) {
        (Recording::Off, Some(key)) => parse(key)
            .iter()
            .enumerate()
            .map(|(at, stroke)| {
                Keycap::waiting_for(
                    format!("shortcut-{id}-{at}"),
                    gpui_kit::component::kbd::Kbd::format(stroke),
                )
            })
            .collect(),
        (Recording::Off, None) if shortcut.keys.is_empty() => {
            vec![Keycap::unset(format!("shortcut-{id}-0"), NOT_SET)]
        }
        (Recording::Off, None) => caps(id, &shortcut.keys),
        (Recording::Start, _) => vec![Keycap::waiting(format!("shortcut-{id}-0"))],
        (Recording::Next(first), _) => {
            let mut keys = caps(id, &parse(first));
            keys.push(Keycap::waiting(format!("shortcut-{id}-next")));
            keys
        }
    };
    let name = match (recording, take) {
        (Recording::Off, Some(key)) => keys_text(&parse(key)),
        (Recording::Off, None) if shortcut.keys.is_empty() => NOT_SET.to_owned(),
        (Recording::Off, None) => keys_text(&shortcut.keys),
        (Recording::Start, _) => "Press a key".to_owned(),
        (Recording::Next(_), _) => "Press the next key".to_owned(),
    };
    let opened = menu.clone();
    let clicked = shortcut.target.to_string();
    let start = shortcut.target.to_string();
    div()
        .id(ElementId::Name(format!("shortcut-{id}").into()))
        .track_focus(focus)
        .key_context(ITEM)
        .cursor_pointer()
        .role(Role::Button)
        .aria_label(name.clone())
        .ui_observe_as(Facts {
            focus: Some(focus.clone()),
            ..Facts::button(name)
        })
        .on_action(cx.listener(move |this, _: &ActivateItem, window, cx| {
            this.begin_shortcut(start.clone(), window, cx);
        }))
        .on_click(cx.listener(move |this, _, window, cx| {
            this.begin_shortcut(clicked.clone(), window, cx);
        }))
        .context_menu(move |menu, _, _| opened.build(menu))
        .child(keycaps(caps, ring, cx))
        .into_any_element()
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
    // The button holds the one handle the wrapper reports, so the page knows where the keyboard
    // is and `reveal_focus` finds the bounds of the control it reached.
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
        .flex_shrink_0()
        .ui_observe_as(Facts {
            focus: Some(scope.clone()),
            ..Facts::button(label)
        })
        .child(
            Button::new(ElementId::Name(
                format!("button-shortcut-{id}-{name}").into(),
            ))
            .small()
            .ghost()
            .label(label.to_owned())
            .track_focus(&scope)
            .on_click(cx.listener(move |this, _, window, cx| act(this, window, cx))),
        )
        .into_any_element()
}

// The Keyboard page's own search and its All | Changed filter: a search narrows this list in
// place, so it never jumps the window to another section.
pub(super) fn tools(kagan: &Kagan, window: &mut Window, cx: &mut Context<Kagan>) -> AnyElement {
    let changed = kagan.settings.shortcuts_filter.read(cx).changed;
    let all = kagan.settings.shortcuts_filter.clone();
    let only_changed = kagan.settings.shortcuts_filter.clone();
    let control = crate::design::Segmented::new("shortcuts-filter", "Show")
        .height(crate::theme::fixed::FORM_CONTROL_HEIGHT)
        .segment(crate::design::Segment::new(
            "shortcuts-filter-all",
            "All",
            !changed,
            move |_: &gpui_kit::ClickEvent, _: &mut Window, cx: &mut App| {
                all.update(cx, |filter, cx| {
                    filter.changed = false;
                    cx.notify();
                });
            },
        ))
        .segment(crate::design::Segment::new(
            "shortcuts-filter-changed",
            "Changed",
            changed,
            move |_: &gpui_kit::ClickEvent, _: &mut Window, cx: &mut App| {
                only_changed.update(cx, |filter, cx| {
                    filter.changed = true;
                    cx.notify();
                });
            },
        ))
        .render(window, cx);
    h_flex()
        .w_full()
        .items_center()
        .gap(px(space(SpaceStep::Sm, cx)))
        .child(div().flex_1().min_w_0().child(crate::design::search_field(
            "shortcuts-search",
            "Search shortcuts",
            &kagan.settings.shortcuts,
            window,
            cx,
        )))
        .child(control)
        .into_any_element()
}
