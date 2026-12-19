use gpui::{App, Context, Entity, IntoElement, Role, SharedString, Window, px};

use super::row::{Row, row};
use crate::kagan::Kagan;
use crate::kagan::controls::{choice_button, choice_item, control};
use crate::theme::ThemeState;
use crate::ui_registry::Facts;

#[derive(Default)]
pub(in crate::kagan) struct FontSelect {
    selected: String,
}

impl FontSelect {
    pub(super) fn selected_value(&self) -> Option<&String> {
        (!self.selected.is_empty()).then_some(&self.selected)
    }

    pub(super) fn set_selected(&mut self, value: &str) {
        self.selected.replace_range(.., value);
    }
}

#[derive(Clone, Copy)]
pub(in crate::kagan) enum FontKind {
    Ui,
    Terminal,
}

impl FontKind {
    fn id(self) -> &'static str {
        match self {
            Self::Ui => "ui-font",
            Self::Terminal => "terminal-font",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Ui => "UI font",
            Self::Terminal => "Terminal font",
        }
    }

    fn note(self) -> &'static str {
        match self {
            Self::Ui => "Menus, lists and text. Default is Inter.",
            Self::Terminal => "The terminal, code and diffs. Default is JetBrains Mono.",
        }
    }

    fn pref(self) -> &'static str {
        match self {
            Self::Ui => kg_domain::prefs::FONT_UI,
            Self::Terminal => kg_domain::prefs::FONT_TERMINAL,
        }
    }

    fn monospace_only(self) -> bool {
        matches!(self, Self::Terminal)
    }
}

pub(super) fn font_row(
    kind: FontKind,
    state: &Entity<FontSelect>,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) -> Row {
    let id = kind.id();
    let title = kind.title();
    let note = kind.note();
    let pref = kind.pref();
    let current = state.read(cx).selected_value().cloned().unwrap_or_default();
    let shown = if current.is_empty() {
        "Default".to_owned()
    } else {
        current.clone()
    };
    let focus = crate::kagan::tab_stop(window, cx, format!("{id}-focus"));
    let items = font_items(cx, kind.monospace_only());
    let entity = state.clone();
    let menu_id = id.to_owned();
    let picker = control(
        id.to_owned(),
        Facts {
            role: Role::ComboBox,
            focus: Some(focus.clone()),
            value: Some(shown.clone().into()),
            ..Facts::button(title)
        },
        choice_button(
            id,
            shown.clone(),
            &focus,
            crate::design::Height::Form,
            move |menu, _, _| {
                items.iter().enumerate().fold(
                    menu.scrollable(true)
                        .max_w(px(crate::design::geometry::forms::FONT_MENU_WIDTH)),
                    |menu, (index, item)| {
                        let value = item.value.clone();
                        let picked = entity.clone();
                        let value_for_pick = value.clone();
                        menu.item(
                            choice_item(
                                format!("{menu_id}-{index}"),
                                item.title.to_string(),
                                item.value == current,
                            )
                            .on_click(move |_, _, cx| {
                                crate::kagan::layout::save(pref, value_for_pick.clone(), cx);
                                picked.update(cx, |state, cx| {
                                    state.selected.clone_from(&value_for_pick);
                                    cx.notify();
                                });
                            }),
                        )
                    },
                )
            },
        ),
    )
    .into_any_element();
    row(id, title, note, picker)
}

#[derive(Clone)]
pub(in crate::kagan) struct FontItem {
    value: String,
    title: SharedString,
}

pub(super) fn font_items(cx: &App, monospace_only: bool) -> Vec<FontItem> {
    let state = ThemeState::global(cx).read(cx);
    let families = if monospace_only {
        &state.monospace_fonts
    } else {
        &state.installed_fonts
    };
    std::iter::once(FontItem {
        value: String::new(),
        title: SharedString::from("Default"),
    })
    .chain(families.iter().map(|name| FontItem {
        title: SharedString::from(name.clone()),
        value: name.clone(),
    }))
    .collect()
}
