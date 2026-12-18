use gpui::{App, IntoElement as _, ParentElement as _, Styled as _, Window};
use kg_domain::LayoutPreset;
use kg_kit::component::h_flex;
use kg_kit::component::menu::{PopupMenu, PopupMenuItem};

use super::row::{Row, row};
use crate::design;
use crate::kagan::controls::{choice_item, choice_trigger};
use crate::kagan::layout::presets::{self, PresetEntry};
use crate::theme::SpaceScale as _;

fn preset_menu(menu: PopupMenu, presets: Vec<PresetEntry>, selected: Option<&str>) -> PopupMenu {
    if presets.is_empty() {
        return menu.item(PopupMenuItem::label("No layout presets"));
    }
    presets
        .into_iter()
        .fold(menu.scrollable(true), |menu, entry| {
            let picked = selected == Some(entry.id.as_str());
            let id = entry.id.clone();
            let preset = entry.preset.clone();
            let item = choice_item(format!("layout-preset-{}", entry.id), entry.title(), picked);
            menu.item(item.on_click(move |_, _, cx| {
                presets::apply(&preset, cx);
                presets::select(Some(id.clone()), cx);
            }))
        })
}

pub(super) fn preset_row(window: &mut Window, cx: &mut App) -> Row {
    let catalog = presets::catalog(cx);
    let shown = catalog
        .selected
        .as_deref()
        .and_then(|id| catalog.presets.iter().find(|entry| entry.id == id))
        .map_or_else(|| "Built-in".to_owned(), PresetEntry::title);
    let note = if catalog.skipped.is_empty() {
        "A JSON file in the layouts folder sets widths, visibility, density and slots. Built-in returns to kagan’s defaults."
            .to_owned()
    } else {
        format!(
            "Skipped unreadable layout presets: {}.",
            catalog.skipped.join(", ")
        )
    };
    let focus = crate::kagan::tab_stop(window, cx, "layout-preset-focus");
    let presets_for_menu = catalog.presets;
    let selected = catalog.selected;
    let trigger = choice_trigger(&focus, "layout-preset", shown, move |menu, _, _| {
        preset_menu(menu, presets_for_menu.clone(), selected.as_deref())
    });
    let reset_focus = crate::kagan::tab_stop(window, cx, "layout-reset-focus");
    let reset = design::Button::secondary("layout-reset", "Reset to built-in")
        .focus(&reset_focus)
        .on_click(move |_, _, cx| {
            presets::apply(&LayoutPreset::default(), cx);
            presets::select(None, cx);
        });
    let control = h_flex()
        .gap_sm(cx)
        .items_center()
        .child(trigger)
        .child(reset)
        .into_any_element();
    let mut item = row("layout-preset", "Layout preset", &note, control);
    item.keywords = "layout preset widths density sidebar drawer slots".into();
    item
}
