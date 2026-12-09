use crate::theme::TypeScale as _;

use gpui_kit::component::ThemeMode;
use gpui_kit::component::button::Button;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ElementId, FocusHandle, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, Role, SharedString, StatefulInteractiveElement as _, Styled as _,
    Window, div, px, rems,
};
use kg_domain::{Appearance, DEFAULT_THEME, Op, PreferenceOp, ThemeFile, ThemeOp};
use serde_json::json;

use super::row::{Group, Row, group, row, save};
use super::{ActivateItem, ITEM, Kagan};
use crate::design::choice::ChoiceExt as _;
use crate::kagan::controls::control;
use crate::theme::{CatalogEntry, Density, Source, SpaceStep, ThemeState, space, swatches};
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
    let (error, in_use, mode) = (
        state.error.clone(),
        state.settings.theme.clone(),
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
                let focus = super::super::tab_stop(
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
                let selected = entry.id == in_use;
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
    // The tiles fill the row and wrap only when the row is too narrow for another one: four sit
    // on the settings row at its widest, and the last row starts on the first tile's spine.
    let cards = h_flex()
        .flex_wrap()
        .gap(px(space(SpaceStep::Md, cx)))
        .w_full()
        .children(cards);
    let mut column = v_flex().gap_2();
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

// A theme file that will not load says so once, above the grid: the parser's own words stay in the
// tooltip, and the two doors beside it are the file and another theme.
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
    let mut actions = h_flex().gap_1().justify_end().flex_shrink_0();
    if let Some(path) = ThemeState::global(cx).read(cx).file_of(id) {
        let url = url::Url::from_file_path(path).ok();
        let focus = super::super::tab_stop(window, cx, "theme-open-file-focus");
        actions = actions.child(super::super::controls::reported(
            "theme-open-file",
            Facts {
                focus: Some(focus.clone()),
                ..Facts::button("Open the file")
            },
            Button::new("button-theme-open-file")
                .small()
                .outline()
                .label("Open the file")
                .track_focus(&focus)
                .on_click(move |_, _, cx| {
                    if let Some(url) = &url {
                        cx.open_url(url.as_str());
                    }
                }),
        ));
    }
    let focus = super::super::tab_stop(window, cx, "theme-choose-another-focus");
    actions = actions.child(super::super::controls::reported(
        "theme-choose-another",
        Facts {
            focus: Some(focus.clone()),
            ..Facts::button("Choose another theme")
        },
        Button::new("button-theme-choose-another")
            .small()
            .outline()
            .label("Choose another theme")
            .track_focus(&focus)
            .on_click(move |_, _, cx| save_theme(DEFAULT_THEME.into(), cx)),
    ));
    h_flex()
        .id("theme-broken-notice")
        .ui_container()
        .aria_label(title.clone())
        .tooltip(move |window, cx| {
            gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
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
    let new_focus = super::super::tab_stop(window, cx, "theme-new-focus");
    let folder_focus = super::super::tab_stop(window, cx, "theme-folder-focus");
    // The action writes a copy at once, so its label says Copy and names the theme it copies.
    let copy = format!("Copy {}", crate::theme::theme_summary(cx).0);
    h_flex()
        .min_w_0()
        .gap_1()
        .justify_end()
        // The copy's label shrinks and ellipsizes, with the whole sentence in its tooltip, so a
        // long theme name never pushes the folder door past the row.
        .child(
            super::super::controls::reported(
                "theme-new",
                Facts {
                    focus: Some(new_focus.clone()),
                    ..Facts::button(copy.clone())
                },
                Button::new("button-theme-new")
                    .small()
                    .outline()
                    .label(copy.clone())
                    .tooltip(copy)
                    .min_w_0()
                    .flex_shrink(1.)
                    .track_focus(&new_focus)
                    .on_click(super::super::controls::dispatch(super::super::NewTheme)),
            )
            .min_w_0()
            .flex_shrink(1.),
        )
        .child(
            super::super::controls::reported(
                "theme-folder",
                Facts {
                    focus: Some(folder_focus.clone()),
                    ..Facts::button("Open themes folder")
                },
                Button::new("button-theme-folder")
                    .small()
                    .outline()
                    .label("Open themes folder")
                    .track_focus(&folder_focus)
                    .on_click(super::super::controls::dispatch(super::super::OpenThemes)),
            )
            .flex_shrink_0(),
        )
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
                    gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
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
        Source::Plugin(name) => name.clone(),
    };
    let (clicked, activated) = (id.clone(), id.clone());
    let label = if selected {
        format!("{} theme, in use", file.name)
    } else {
        format!("{} theme", file.name)
    };
    let card = v_flex()
        .id(ElementId::Name(format!("theme-card-{id}").into()))
        .w_full()
        .h(px(72.))
        .px(px(space(SpaceStep::Sm, cx)))
        .py(px(space(SpaceStep::Sm, cx)))
        .gap(px(space(SpaceStep::Xs, cx)))
        .rounded(look.radius)
        .border_1()
        .border_color(look.line)
        .when(selected, |card| card.chosen(cx))
        .cursor_pointer()
        .child(
            h_flex()
                .justify_between()
                .items_center()
                .child(
                    h_flex()
                        .gap_1()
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
    let focused = focus.is_focused(window);
    let hover_id = id.clone();
    div()
        .id(ElementId::Name(format!("theme-{id}").into()))
        .relative()
        .min_w(px(crate::design::fixed::TILE_MIN))
        .flex_basis(px(crate::design::fixed::TILE_MIN))
        .on_hover(move |hovered, _, cx| {
            ThemeState::global(cx).update(cx, |state, cx| {
                if *hovered {
                    state.preview(&hover_id, cx);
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
            let ring = crate::design::FOCUS_WIDTH;
            div()
                .absolute()
                .top(px(-ring))
                .left(px(-ring))
                .right(px(-ring))
                .bottom(px(-ring))
                .border_2()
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
            gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
        })
        .aria_label(label)
        .child(
            v_flex()
                .w_full()
                .h(px(72.))
                .px(px(space(SpaceStep::Sm, cx)))
                .py(px(space(SpaceStep::Sm, cx)))
                .gap(px(space(SpaceStep::Xs, cx)))
                .rounded(look.radius)
                .border_1()
                .border_color(look.line)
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
        .size(rems(0.875))
        .rounded(rems(0.1875))
        .border_1()
        .border_color(line)
        .bg(color)
}

pub(super) fn terminal_size(kagan: &Kagan) -> Row {
    let size = kagan.terminal_font_size;
    let buttons = h_flex()
        .gap_1()
        .child(control(
            "terminal-size-smaller",
            Facts {
                disabled: size <= kg_domain::prefs::TERMINAL_FONT_MIN,
                ..Facts::button("Smaller terminal text")
            },
            Button::new("button-terminal-size-smaller")
                .small()
                .outline()
                .label("−")
                .accessibility_label("Smaller terminal text")
                .disabled(size <= kg_domain::prefs::TERMINAL_FONT_MIN)
                .on_click(super::super::controls::dispatch(super::super::Smaller)),
        ))
        .child(div().child(format!("{size} pt")))
        .child(control(
            "terminal-size-bigger",
            Facts {
                disabled: size >= kg_domain::prefs::TERMINAL_FONT_MAX,
                ..Facts::button("Bigger terminal text")
            },
            Button::new("button-terminal-size-bigger")
                .small()
                .outline()
                .label("+")
                .accessibility_label("Bigger terminal text")
                .disabled(size >= kg_domain::prefs::TERMINAL_FONT_MAX)
                .on_click(super::super::controls::dispatch(super::super::Bigger)),
        ));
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
