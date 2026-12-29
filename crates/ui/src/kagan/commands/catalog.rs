use crate::kagan::actions::{Close, Docs, Hide, HideOthers, Minimize, Quit, Zoom};
use std::rc::Rc;

use crate::design::Kbd;
#[cfg(feature = "desktop")]
use crate::run_command::RunCommand;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    Action, App, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, WeakEntity, Window, div, px, relative,
};
use kg_core::{SHORTCUTS, ShortcutWhen};
use kg_domain::Link;
#[cfg(feature = "desktop")]
use kg_domain::{Op, PluginOp, SettingsOp, SurfaceOp};
use kg_kit::component::command::{Command, CommandGroup, CommandItem};
use kg_kit::component::{ActiveTheme as _, Disableable as _, IndexPath, h_flex, v_flex};
#[cfg(feature = "desktop")]
use kg_plugins::CommandWhen;

use super::page::{page_rows, search_row};
use crate::design;
use crate::design::geometry::pages;
use crate::kagan::Kagan;
use crate::kagan::commands::state::{CommandList, Entry, Run};
use crate::kagan::screen::state::Shown;
use crate::theme::{SpaceScale as _, SpaceStep, TypeScale as _, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;
use kg_domain::Keymap;

pub(super) fn commands(
    kagan: &Kagan,
    list: &CommandList,
    this: WeakEntity<Kagan>,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) -> (Command, usize) {
    let query = list.query.read(cx).value().to_string();
    let keymap = crate::HostClient::global(cx).keymap(cx);
    let groups = match list.catalog.as_ref() {
        Some((cached, groups)) if *cached == query => Vec::clone(groups),
        _ => entries(kagan, &query, &keymap, cx),
    };
    let back = list.back.clone().unwrap_or_else(|| kagan.focus.clone());
    let open =
        crate::kagan::chord::chord_for("OpenCommandList", &keymap, kg_domain::KeyPlatform::host());
    // Built from the rows the field leaves, because the kit confirms by the drawn row's path.
    let runs: Rc<Vec<Vec<Run>>> = Rc::new(
        groups
            .iter()
            .map(|(_, entries)| entries.iter().map(|entry| entry.run.clone()).collect())
            .collect(),
    );
    let heights: Vec<f32> = groups
        .iter()
        .flat_map(|(_, entries)| entries.iter())
        .map(|entry| {
            if entry.off.is_some() {
                design::ROW_TWO_LINE
            } else {
                design::ROW_ONE_LINE
            }
        })
        .collect();
    let page = page_rows(heights.iter().copied());
    let fade = design::overlay::list_fade(groups.len(), heights.iter().copied());
    let command =
        groups
            .into_iter()
            .fold(Command::new(&list.state), |command, (title, entries)| {
                let items = entries.into_iter().map(|entry| {
                    let keys = match (&entry.chord, &entry.run) {
                        (Some(chord), _) => strokes(chord),
                        (None, Run::Action(action)) => window
                            .highest_precedence_binding_for_action_in(action.as_ref(), &back)
                            .map_or_default(|binding| {
                                binding
                                    .keystrokes()
                                    .iter()
                                    .map(|key| key.inner().clone())
                                    .collect()
                            }),
                        #[cfg(feature = "desktop")]
                        _ => Vec::new(),
                    };
                    command_item(entry, keys)
                });
                command.group(CommandGroup::new().label(title).items(items))
            });
    let footer_key = strokes(&open).into_iter().next();
    let (query, mode) = (list.query.clone(), list.mode);
    (
        command
            .searchable(false)
            .bordered(false)
            .max_h(px(pages::COMMAND_HEIGHT))
            .header(move |_, window, cx| search_row(mode, &query, window, cx))
            .footer(move |_, _, cx| {
                let muted = cx.theme().muted_foreground;
                let keys = footer_key.clone();
                let trailing = h_flex()
                    .id("command-list-footer")
                    .ui_observe_as(Facts::label(
                        "Command list key",
                        crate::kagan::controls::keys_text(footer_key.iter()),
                    ))
                    .items_center()
                    .gap(px(pages::COMMAND_FOOTER_GAP))
                    .child(div().type_caption(cx).text_color(muted).child("This list"))
                    .children(keys.map(Kbd::new))
                    .into_any_element();
                design::overlay::footer(Some(trailing), fade, cx)
            })
            .on_confirm(move |index: IndexPath, window, cx| {
                let Some(run) = runs
                    .get(index.section)
                    .and_then(|runs| runs.get(index.row))
                    .cloned()
                else {
                    return;
                };
                _ = this.update(cx, |this, cx| this.run_entry(run, window, cx));
            }),
        page,
    )
}

// The kit's filter, which the layer's own field takes over: a row shows when its label or any of
// its search words holds the query, ignoring case.
pub(super) fn holds<'a>(
    query: &str,
    label: &str,
    words: impl IntoIterator<Item = &'a str>,
) -> bool {
    holds_folded(&query.to_lowercase(), label, words)
}

fn holds_folded<'a>(query: &str, label: &str, words: impl IntoIterator<Item = &'a str>) -> bool {
    if query.is_empty() {
        return true;
    }
    label.to_lowercase().contains(query)
        || words
            .into_iter()
            .any(|word| word.to_lowercase().contains(query))
}

pub(super) fn strokes(chord: &str) -> Vec<gpui::Keystroke> {
    chord
        .split_whitespace()
        .filter_map(|key| crate::keys::parse_key(key).ok())
        .collect()
}

fn command_item(entry: Entry, keys: Vec<gpui::Keystroke>) -> CommandItem {
    let Entry {
        id,
        label,
        off,
        plugin,
        ..
    } = entry;
    key_item(
        "command",
        &id,
        &label,
        keys,
        off,
        plugin.map(SharedString::from).into_iter().collect(),
    )
}

pub(super) fn key_item(
    prefix: &str,
    id: &str,
    label: &str,
    keys: Vec<gpui::Keystroke>,
    off: Option<&'static str>,
    keywords: Vec<SharedString>,
) -> CommandItem {
    let text = crate::kagan::controls::keys_text(&keys);
    let (prefix, id, label) = (prefix.to_owned(), id.to_owned(), label.to_owned());
    CommandItem::new()
        .label(label.clone())
        .keywords(keywords)
        .disabled(off.is_some())
        .child(move |_, cx| {
            let muted = cx.theme().muted_foreground;
            h_flex()
                .id(ElementId::Name(format!("{prefix}-{id}").into()))
                .ui_observe_as(Facts {
                    value: Some(text.clone().into()),
                    disabled: off.is_some(),
                    hint: off.map(SharedString::from),
                    ..Facts::button(label.clone())
                })
                .w_full()
                .gap_sm(cx)
                .justify_between()
                .line_height(relative(1.2))
                .h(px(if off.is_some() {
                    pages::COMMAND_ROW_TWO_CONTENT
                } else {
                    pages::COMMAND_ROW_ONE_CONTENT
                }))
                .child(
                    v_flex()
                        .min_w_0()
                        .child(
                            div()
                                .text_ellipsis()
                                .when(off.is_some(), |row| row.text_color(muted))
                                .child(label.clone()),
                        )
                        .children(
                            off.map(|off| div().type_caption(cx).text_color(muted).child(off)),
                        ),
                )
                .child(
                    h_flex()
                        .gap(px(space(SpaceStep::Xs, cx)))
                        .flex_shrink_0()
                        .children(keys.iter().cloned().map(key_cap)),
                )
        })
}

fn key_cap(stroke: gpui::Keystroke) -> Kbd {
    if stroke.key == "escape" && !stroke.modifiers.modified() {
        Kbd::label("Esc")
    } else {
        Kbd::new(stroke)
    }
}

// Why a command cannot run in the window as it is now, said on its row.
fn why_off(when: ShortcutWhen, kagan: &Kagan, cx: &App) -> Option<&'static str> {
    match when {
        ShortcutWhen::Review if kagan.screen.review().is_none() => Some("Open a review first."),
        ShortcutWhen::NewThread if !matches!(kagan.screen.shown(), Shown::Start(_)) => {
            Some("Open New thread first.")
        }
        ShortcutWhen::Thread if kagan.shown_thread(cx).is_none() => Some("Open a thread first."),
        ShortcutWhen::Chat
            if !kagan.shown_thread(cx).is_some_and(|id| {
                kagan
                    .record(&id, cx)
                    .is_some_and(|thread| thread.link == Link::Acp)
            }) =>
        {
            Some("Open a chat first.")
        }
        ShortcutWhen::SavedPrompts => Some("Open Saved prompts first."),
        _ => None,
    }
}

pub(super) fn entries(
    kagan: &Kagan,
    query: &str,
    keymap: &Keymap,
    cx: &mut Context<Kagan>,
) -> Vec<(String, Vec<Entry>)> {
    let query = query.to_lowercase();
    #[cfg(feature = "desktop")]
    let thread = kagan.shown_thread(cx).is_some();
    #[cfg(feature = "desktop")]
    let project = kagan.shown_project(cx).is_some();
    let mut groups: Vec<(String, Vec<Entry>)> = GROUPS
        .iter()
        .map(|group| ((*group).to_owned(), Vec::new()))
        .collect();
    let mut add = |group: &str,
                   id: &str,
                   label: &str,
                   off: Option<&'static str>,
                   run: Run,
                   chord: Option<String>| {
        if let Some((_, entries)) = groups.iter_mut().find(|(title, _)| title == group) {
            entries.push(Entry {
                id: id.to_owned(),
                label: label.to_owned(),
                off,
                run,
                plugin: None,
                chord,
            });
        }
    };
    let platform = kg_domain::KeyPlatform::host();
    for shortcut in SHORTCUTS {
        let Ok(action) = cx.build_action(shortcut.action, None) else {
            continue;
        };
        let chord = crate::kagan::chord::chord_for(shortcut.name, keymap, platform);
        add(
            shortcut.command_group.title(),
            shortcut.name,
            shortcut.label,
            why_off(shortcut.when, kagan, cx),
            Run::Action(action.into()),
            Some(chord),
        );
    }
    for (group, id, label, when, action) in menu_keys() {
        add(
            group,
            id,
            label,
            why_off(when, kagan, cx),
            Run::Action(action),
            None,
        );
    }
    #[cfg(feature = "desktop")]
    {
        add(
            "Plugins",
            "ManagePlugins",
            "Manage plugins",
            None,
            Run::Op(Rc::new(Op::Settings(SettingsOp::Plugins))),
            None,
        );
        add(
            "Plugins",
            "NewPlugin",
            "New plugin…",
            None,
            Run::Op(Rc::new(Op::Plugin(PluginOp::Start))),
            None,
        );
        push_plugin_commands(&mut groups, thread, project, cx);
        add_doors(&mut groups, cx);
    }
    #[cfg(not(feature = "desktop"))]
    let _ = (kagan, cx);
    groups.retain_mut(|(_, entries)| {
        entries.retain(|entry| {
            holds_folded(
                &query,
                &entry.label,
                entry.plugin.iter().map(String::as_str),
            )
        });
        !entries.is_empty()
    });
    groups
}
#[cfg(feature = "desktop")]
fn push_plugin_commands(
    groups: &mut Vec<(String, Vec<Entry>)>,
    thread: bool,
    project: bool,
    cx: &App,
) {
    for (plugin, name, commands) in crate::kagan::settings::plugin_commands(cx) {
        let refused = crate::plugins::refused(cx);
        let entries = commands
            .into_iter()
            .map(|command| {
                let action = command.action();
                let key = command
                    .key
                    .clone()
                    .filter(|_| !refused.iter().any(|refused| refused.action == action));
                Entry {
                    id: format!("{}-{}", plugin.0, command.id),
                    label: command.title.clone(),
                    off: match command.when {
                        CommandWhen::Thread if !thread => Some("Open a thread first."),
                        CommandWhen::Project if !project => Some("Choose a project first."),
                        _ => None,
                    },
                    run: Run::Action(Rc::new(RunCommand::new(plugin.clone(), command.id))),
                    plugin: Some(name.clone()),
                    chord: key,
                }
            })
            .collect();
        groups.push((name, entries));
    }
}

// Every plugin door is a row under its plugin's group, so two keys find it.
#[cfg(feature = "desktop")]
fn add_doors(groups: &mut Vec<(String, Vec<Entry>)>, cx: &App) {
    for item in crate::kagan::surface::doors(cx) {
        let name = crate::kagan::surface::plugin_title(&item.plugin, cx);
        let entry = Entry {
            id: format!(
                "open-{}",
                crate::kagan::surface::row_id(&item.plugin, &item.id)
            ),
            label: format!("Open {}", item.title),
            off: None,
            run: Run::Op(Rc::new(Op::Surface(SurfaceOp::Open {
                plugin: item.plugin.clone(),
                id: item.id,
            }))),
            plugin: Some(name.clone()),
            chord: None,
        };
        match groups.iter_mut().find(|(title, _)| title == &name) {
            Some((_, entries)) => entries.push(entry),
            None => groups.push((name, vec![entry])),
        }
    }
}

const GROUPS: [&str; 7] = [
    "Threads",
    "New thread",
    "Review",
    "Window",
    "Settings",
    "Plugins",
    "Help",
];

type Keyless = (
    &'static str,
    &'static str,
    &'static str,
    ShortcutWhen,
    Rc<dyn Action>,
);

fn menu_keys() -> [Keyless; 8] {
    [
        (
            "Help",
            "Docs",
            "kagan Docs",
            ShortcutWhen::Always,
            Rc::new(Docs),
        ),
        (
            "Window",
            "FocusLatestToast",
            "Focus latest toast",
            ShortcutWhen::Always,
            Rc::new(crate::kagan::actions::FocusLatestToast),
        ),
        (
            "Window",
            "Minimize",
            "Minimize",
            ShortcutWhen::Always,
            Rc::new(Minimize),
        ),
        (
            "Window",
            "Zoom",
            "Zoom",
            ShortcutWhen::Always,
            Rc::new(Zoom),
        ),
        (
            "Window",
            "Hide",
            "Hide kagan",
            ShortcutWhen::Always,
            Rc::new(Hide),
        ),
        (
            "Window",
            "HideOthers",
            "Hide others",
            ShortcutWhen::Always,
            Rc::new(HideOthers),
        ),
        (
            "Window",
            "Close",
            "Close window",
            ShortcutWhen::Always,
            Rc::new(Close),
        ),
        (
            "Window",
            "Quit",
            "Quit kagan",
            ShortcutWhen::Always,
            Rc::new(Quit),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::{holds, holds_folded};

    #[test]
    fn holds_matches_ignoring_case_and_empty_queries() {
        assert!(holds("", "Anything", std::iter::empty()));
        assert!(holds_folded("alpha tool", "Alpha tool", std::iter::empty()));
        assert!(!holds_folded("beta", "Alpha tool", std::iter::empty()));
        assert!(holds("ALPHA", "Alpha tool", std::iter::empty()));
    }
}
