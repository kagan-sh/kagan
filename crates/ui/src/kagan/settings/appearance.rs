use crate::design::{self, FOCUS_WIDTH, SpaceScale as _, geometry::forms};
use crate::theme::{
    CatalogEntry, Density, Source, SpaceStep, ThemeState, TypeScale as _, space, swatches,
};

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, ElementId, FocusHandle, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, Role, SharedString, StatefulInteractiveElement as _, Styled as _,
    Window, div, px,
};
use kg_core::ThemeFile;
use kg_domain::{Appearance, DEFAULT_THEME, Op, PreferenceOp, ThemeOp};
use kg_kit::component::ThemeMode;
use kg_kit::component::{ActiveTheme as _, h_flex, v_flex};
use serde_json::json;

use super::Kagan;
use super::row::{Group, Row, group, row, save};
use crate::design::choice::ChoiceExt as _;
use crate::kagan::settings::state::{ActivateItem, ITEM};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

pub(super) fn theme_group(window: &mut Window, cx: &mut App) -> Group {
    group(
        "theme",
        "Theme",
        vec![Row {
            wide: true,
            alias: Some("theme"),
            title_actions: Some(theme_actions(window, cx)),
            ..row(
                "theme",
                "Theme",
                "The colors of the window and the terminal.",
                theme_cards(window, cx),
            )
        }],
    )
}

#[derive(Clone, Copy)]
pub(super) struct CardLook {
    line: Hsla,
    radius: Pixels,
    ring: Hsla,
    danger: Hsla,
    muted: Hsla,
}

pub(super) fn theme_cards(window: &mut Window, cx: &mut App) -> AnyElement {
    let state = ThemeState::global(cx).read(cx);
    let (error, configured, in_use, mode) = (
        state.error.clone(),
        state.settings.theme.clone(),
        state
            .applied_id
            .clone()
            .unwrap_or_else(|| DEFAULT_THEME.to_owned()),
        state.mode,
    );
    let catalog = state.catalog.clone();
    let theme = cx.theme();
    let look = CardLook {
        line: theme.border,
        radius: theme.radius,
        ring: theme.ring,
        danger: theme.danger,
        muted: theme.muted_foreground,
    };
    let applied = crate::theme::theme_summary(cx).0;
    let mut focused = None;
    let mut broken = None;
    let mut broken_in_use = false;
    let mut cards = Vec::new();
    for entry in catalog {
        match &entry.file {
            Ok(file) => {
                let focus = crate::design::tab_stop(
                    window,
                    cx,
                    SharedString::from(format!("theme-focus-{}", entry.id)),
                );
                if focus.is_focused(window) {
                    focused = Some(entry.id.clone());
                }
                let selected = entry.id == in_use;
                let card = Card {
                    entry: &entry,
                    file,
                    selected,
                    focus: &focus,
                };
                cards.push(theme_card(card, mode, look, window, cx));
            }
            Err(problem) => {
                let selected = entry.id == configured;
                if broken.is_none() || (selected && !broken_in_use) {
                    broken = Some((entry.clone(), problem.clone()));
                    broken_in_use = selected;
                }
                cards.push(broken_card(&entry.id, problem, look, cx));
            }
        }
    }
    cx.defer(move |cx| {
        ThemeState::global(cx).update(cx, |state, cx| {
            state.follow_focus(focused.as_deref(), cx);
        });
    });
    let cards = h_flex()
        .flex_wrap()
        .gap(px(space(SpaceStep::Md, cx)))
        .w_full()
        .children(cards);
    let mut column = v_flex().gap_sm(cx);
    if let Some(error) = error {
        column = column.child(
            div()
                .id("theme-error")
                .ui_container()
                .aria_label(SharedString::from(error.clone()))
                .type_caption(cx)
                .text_color(look.danger)
                .child(error),
        );
    }
    if let Some((entry, problem)) = broken {
        column = column.child(broken_notice(
            &entry.id, &problem, &applied, look, window, cx,
        ));
    }
    column.child(cards).into_any_element()
}

fn broken_notice(
    id: &str,
    problem: &str,
    applied: &str,
    look: CardLook,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let title = format!("{id} could not be read.");
    let fallback = format!("Using {applied} until it is fixed.");
    let tip = problem.to_owned();
    let mut actions = h_flex()
        .gap(px(space(SpaceStep::Xs, cx)))
        .justify_end()
        .flex_shrink_0();
    let remote = crate::HostClient::global(cx).is_remote();
    if let Some(path) = ThemeState::global(cx).read(cx).file_of(id)
        && !remote
    {
        let url = url::Url::from_file_path(path).ok();
        let focus = crate::design::tab_stop(window, cx, "theme-open-file-focus");
        actions = actions.child(
            design::Button::secondary("theme-open-file", "Open the file")
                .focus(&focus)
                .on_click(move |_, _, cx| {
                    if let Some(url) = &url {
                        cx.open_url(url.as_str());
                    }
                }),
        );
    }
    let focus = crate::design::tab_stop(window, cx, "theme-choose-another-focus");
    actions = actions.child(
        design::Button::secondary("theme-choose-another", "Choose another theme")
            .focus(&focus)
            .on_click(move |_, _, cx| save_theme(DEFAULT_THEME.into(), cx)),
    );
    h_flex()
        .id("theme-broken-notice")
        .ui_container()
        .aria_label(title.clone())
        .tooltip(move |window, cx| {
            kg_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
        })
        .w_full()
        .items_center()
        .gap(px(space(SpaceStep::Sm, cx)))
        .p(px(space(SpaceStep::Md, cx)))
        .rounded(look.radius)
        .border_1()
        .border_color(look.line)
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap(px(space(SpaceStep::Xs, cx)))
                .child(div().type_body(cx).text_color(look.danger).child(title))
                .child(
                    div()
                        .type_caption(cx)
                        .text_color(look.muted)
                        .child(fallback),
                ),
        )
        .child(actions)
        .into_any_element()
}

pub(super) fn theme_actions(window: &mut Window, cx: &mut App) -> AnyElement {
    let new_focus = crate::design::tab_stop(window, cx, "theme-new-focus");
    let folder_focus = crate::design::tab_stop(window, cx, "theme-folder-focus");
    let copy = format!("Copy {}", crate::theme::theme_summary(cx).0);
    let remote = crate::HostClient::global(cx).is_remote();
    let mut new_theme = design::Button::secondary("theme-new", copy.clone())
        .tooltip(copy)
        .focus(&new_focus)
        .on_click(crate::kagan::controls::dispatch(
            crate::kagan::actions::NewTheme,
        ));
    let mut folder_theme = design::Button::secondary("theme-folder", "Open themes folder")
        .focus(&folder_focus)
        .on_click(crate::kagan::controls::dispatch(
            crate::kagan::actions::OpenThemes,
        ));
    if remote {
        let reason = "Theme files live on the host; manage them from a window on that host.";
        new_theme = new_theme.disabled(reason);
        folder_theme = folder_theme.disabled(reason);
    }
    h_flex()
        .min_w_0()
        .gap(px(space(SpaceStep::Xs, cx)))
        .justify_end()
        // The copy's label shrinks and ellipsizes, with the whole sentence in its tooltip, so a
        // long theme name never pushes the folder door past the row.
        .child(div().min_w_0().flex_shrink(1.).child(new_theme))
        .child(div().flex_shrink_0().child(folder_theme))
        .into_any_element()
}

#[derive(Clone, Copy)]
pub(super) struct Card<'a> {
    pub(super) entry: &'a CatalogEntry,
    pub(super) file: &'a ThemeFile,
    pub(super) selected: bool,
    pub(super) focus: &'a FocusHandle,
}

// A tile's name over its source: the name is one line with an ellipsis and the whole name in its
// tooltip; the source is the quiet line under it.
fn tile_text(id: &str, name: SharedString, source: String, muted: Hsla, cx: &App) -> AnyElement {
    let tip = name.clone();
    v_flex()
        .min_w_0()
        .gap(px(space(SpaceStep::Xs, cx)))
        .child(
            div()
                .id(ElementId::Name(format!("theme-name-{id}").into()))
                .ui_container()
                .w_full()
                .min_w_0()
                .whitespace_nowrap()
                .text_ellipsis()
                .type_caption(cx)
                .tooltip(move |window, cx| {
                    kg_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
                })
                .child(name),
        )
        .child(
            div()
                .id(ElementId::Name(format!("theme-source-{id}").into()))
                .ui_container()
                .type_caption(cx)
                .text_color(muted)
                .child(source),
        )
        .into_any_element()
}

fn card_frame<T: gpui::Styled>(card: T, look: CardLook, cx: &App) -> T {
    card.w_full()
        .h(px(forms::THEME_CARD_HEIGHT))
        .px(px(space(SpaceStep::Sm, cx)))
        .py(px(space(SpaceStep::Sm, cx)))
        .gap(px(space(SpaceStep::Xs, cx)))
        .rounded(look.radius)
        .border_1()
        .border_color(look.line)
}

pub(super) fn theme_card(
    card: Card,
    mode: ThemeMode,
    look: CardLook,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let Card {
        entry,
        file,
        selected,
        focus,
    } = card;
    let id = entry.id.clone();
    let source = match &entry.source {
        Source::Builtin => "Built in".to_owned(),
        Source::User => "Your file".to_owned(),
        #[cfg(feature = "desktop")]
        Source::Plugin(name) => name.clone(),
    };
    let (clicked, activated) = (id.clone(), id.clone());
    let label = if selected {
        format!("{} theme, in use", file.name)
    } else {
        format!("{} theme", file.name)
    };
    let card = card_frame(
        v_flex().id(ElementId::Name(format!("theme-card-{id}").into())),
        look,
        cx,
    )
    .when(selected, |card| card.chosen(cx))
    .cursor_pointer()
    .child(
        h_flex()
            .justify_between()
            .items_center()
            .child(
                h_flex()
                    .gap(px(space(SpaceStep::Xs, cx)))
                    .children(swatches(file, mode).map(|color| swatch(color, look.line))),
            )
            .child(crate::design::choice::slot(selected.then(|| {
                crate::design::choice::check(format!("theme-check-{id}"), cx)
            }))),
    )
    .child(tile_text(
        &id,
        file.name.clone().into(),
        source,
        look.muted,
        cx,
    ))
    .on_click(move |_, _, cx| save_theme(clicked.clone(), cx));
    let focused = focus.is_focused(window) && window.last_input_was_keyboard();
    let hover_id = id.clone();
    div()
        .id(ElementId::Name(format!("theme-{id}").into()))
        .relative()
        .min_w(px(crate::design::fixed::TILE_MIN))
        .flex_basis(px(crate::design::fixed::TILE_MIN))
        .on_hover(move |hovered, _, cx| {
            ThemeState::global(cx).update(cx, |state, cx| {
                if *hovered {
                    state.hover_preview(&hover_id, cx);
                } else {
                    state.end_preview(cx);
                }
            });
        })
        .ui_observe_as(Facts {
            selected: Some(selected),
            focus: Some(focus.clone()),
            ..Facts::button(label.clone())
        })
        .key_context(ITEM)
        .on_action(move |_: &ActivateItem, _, cx| save_theme(activated.clone(), cx))
        .role(Role::Button)
        .aria_label(label)
        .child(card)
        // The ring is its own frame just outside the tile, so choosing and focusing never read
        // alike and the tile keeps its 72 points.
        .children(focused.then(|| {
            let ring = FOCUS_WIDTH;
            div()
                .id(ElementId::Name(format!("theme-ring-{id}").into()))
                .ui_container()
                .absolute()
                .inset(px(-ring))
                .border(px(ring))
                .border_color(look.ring)
                .rounded(look.radius + px(ring))
        }))
        .into_any_element()
}

pub(super) fn broken_card(id: &str, problem: &str, look: CardLook, cx: &App) -> AnyElement {
    let label = format!("{id} theme, does not load: {problem}");
    let tip = problem.to_owned();
    div()
        .id(ElementId::Name(format!("theme-{id}").into()))
        .min_w(px(crate::design::fixed::TILE_MIN))
        .flex_basis(px(crate::design::fixed::TILE_MIN))
        .ui_observe_as(Facts {
            role: Role::Label,
            ..Facts::button(label.clone())
        })
        .tooltip(move |window, cx| {
            kg_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
        })
        .aria_label(label)
        .child(
            card_frame(v_flex(), look, cx)
                .child(div().type_body(cx).child(id.to_owned()))
                .child(
                    div()
                        .type_caption(cx)
                        .text_color(look.danger)
                        .child("Could not be read."),
                ),
        )
        .into_any_element()
}

pub(super) fn save_theme(theme: String, cx: &mut App) {
    ThemeState::global(cx).update(cx, ThemeState::commit_preview);
    let mode = current_mode(cx);
    save(Op::Theme(ThemeOp::Set { theme, mode }), cx);
}

pub(super) fn swatch(color: Hsla, line: Hsla) -> impl IntoElement {
    div()
        .size(px(forms::THEME_SWATCH_SIZE))
        .rounded(px(forms::THEME_SWATCH_RADIUS))
        .border_1()
        .border_color(line)
        .bg(color)
}

pub(super) fn terminal_size(kagan: &Kagan, cx: &App) -> Row {
    let size = kagan.terminal_font_size;
    let mut smaller = design::Button::secondary("terminal-size-smaller", "−")
        .accessible_name("Smaller terminal text")
        .tooltip("Smaller terminal text")
        .on_click(crate::kagan::controls::dispatch(
            crate::kagan::actions::Smaller,
        ));
    if size <= kg_domain::prefs::TERMINAL_FONT_MIN {
        smaller = smaller.disabled("Minimum terminal text size");
    }
    let mut bigger = design::Button::secondary("terminal-size-bigger", "+")
        .accessible_name("Larger terminal text")
        .tooltip("Larger terminal text")
        .on_click(crate::kagan::controls::dispatch(
            crate::kagan::actions::Bigger,
        ));
    if size >= kg_domain::prefs::TERMINAL_FONT_MAX {
        bigger = bigger.disabled("Maximum terminal text size");
    }
    let buttons = h_flex()
        .gap(px(space(SpaceStep::Xs, cx)))
        .child(smaller)
        .child(div().child(format!("{size} pt")))
        .child(bigger);
    row(
        "terminal-font-size",
        "Terminal text size",
        "",
        buttons.into_any_element(),
    )
}

pub(super) fn density_row(window: &mut Window, cx: &mut App) -> Row {
    let in_use = ThemeState::global(cx).read(cx).density;
    let choices = [
        (Density::Compact, "Compact"),
        (Density::Default, "Default"),
        (Density::Roomy, "Roomy"),
    ];
    let mut control = crate::design::Segmented::new("density", "Density");
    for (density, label) in choices {
        let id = density.id();
        control = control.segment(crate::design::Segment::new(
            format!("density-{id}"),
            label,
            density == in_use,
            move |_, _, cx| {
                save(
                    Op::Preference(PreferenceOp::Set {
                        key: kg_domain::prefs::DENSITY.into(),
                        value: json!(id),
                    }),
                    cx,
                );
            },
        ));
    }
    row(
        "density",
        "Density",
        "Compact fits more on screen. Roomy gives rows and spacing more air. Type sizes stay the same.",
        control.render(window, cx),
    )
}

pub(super) fn mode_group(window: &mut Window, cx: &mut App) -> Group {
    let in_use = current_mode(cx);
    let note = match in_use {
        Appearance::System => "Follows the system appearance.",
        Appearance::Light => "Light, whatever the system appearance.",
        Appearance::Dark => "Dark, whatever the system appearance.",
    };
    let choices = [
        (Appearance::System, "system", "System"),
        (Appearance::Light, "light", "Light"),
        (Appearance::Dark, "dark", "Dark"),
    ];
    let mut control = crate::design::Segmented::new("mode", "Mode");
    for (mode, id, label) in choices {
        control = control.segment(crate::design::Segment::new(
            format!("mode-{id}"),
            label,
            mode == in_use,
            move |_, _, cx| {
                let theme = ThemeState::global(cx).read(cx).settings.theme.clone();
                save(Op::Theme(ThemeOp::Set { theme, mode }), cx);
            },
        ));
    }
    group(
        "mode",
        "Mode",
        vec![Row {
            alias: Some("mode"),
            ..row("mode", "Mode", note, control.render(window, cx))
        }],
    )
}

pub(super) fn current_mode(cx: &App) -> Appearance {
    ThemeState::global(cx).read(cx).settings.mode
}
