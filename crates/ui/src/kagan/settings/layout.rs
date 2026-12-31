use crate::kagan::layout::preset::LayoutPreset;
use gpui::{App, IntoElement as _, ParentElement as _, Styled as _, Window};
use kg_kit::component::h_flex;
use kg_kit::component::menu::{PopupMenu, PopupMenuItem};

use super::row::{Row, row};
use crate::design;
use crate::kagan::controls::{choice_item, choice_trigger};
use crate::kagan::layout::presets::{self, PresetEntry};
use crate::theme::SpaceScale as _;

fn apply_built_in(action: crate::kagan::PersonAction, cx: &mut App) {
    presets::apply(&LayoutPreset::default(), action, cx);
    presets::select(None, cx);
}

fn preset_menu(menu: PopupMenu, presets: Vec<PresetEntry>, selected: Option<&str>) -> PopupMenu {
    let menu = menu.scrollable(true).item(
        choice_item(
            "layout-preset-builtin".into(),
            "Built-in".into(),
            selected.is_none(),
        )
        .on_click(|event, _, cx| {
            if let Some(action) = crate::kagan::person::PersonAction::from_click(event) {
                apply_built_in(action, cx);
            }
        }),
    );
    if presets.is_empty() {
        return menu.item(PopupMenuItem::label("No layout presets"));
    }
    presets.into_iter().fold(menu.separator(), |menu, entry| {
        let picked = selected == Some(entry.id.as_str());
        let title = entry.title();
        let item = choice_item(format!("layout-preset-{}", entry.id), title, picked);
        let PresetEntry { id, preset } = entry;
        menu.item(item.on_click(move |event, _, cx| {
            if let Some(action) = crate::kagan::person::PersonAction::from_click(event) {
                presets::apply(&preset, action, cx);
                presets::select(Some(id.clone()), cx);
            }
        }))
    })
}

#[expect(
    clippy::disallowed_methods,
    reason = "desktop client-local layouts folder is created before opening it"
)]
fn open_layouts_folder(cx: &mut App) {
    let Some(data_dir) = crate::HostClient::global(cx).data_dir(cx) else {
        kg_core::log::error(format_args!("a remote host has no local layouts folder"));
        return;
    };
    let dir = data_dir.join("layouts");
    if let Err(error) = std::fs::create_dir_all(&dir) {
        kg_core::log::error(format_args!("could not make the layouts folder: {error}"));
        return;
    }
    match url::Url::from_file_path(&dir) {
        Ok(url) => cx.open_url(url.as_str()),
        Err(()) => kg_core::log::error(format_args!(
            "the layouts folder path is not absolute: {}",
            dir.display()
        )),
    }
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
    let focus = crate::design::tab_stop(window, cx, "layout-preset-focus");
    let presets_for_menu = catalog.presets;
    let selected = catalog.selected;
    let built_in = selected.is_none();
    let trigger = choice_trigger(&focus, "layout-preset", shown, move |menu, _, _| {
        preset_menu(menu, presets_for_menu.clone(), selected.as_deref())
    });
    let reset_focus = crate::design::tab_stop(window, cx, "layout-reset-focus");
    let mut reset = design::Button::secondary("layout-reset", "Reset to built-in")
        .focus(&reset_focus)
        .on_click(move |event, _, cx| {
            if let Some(action) = crate::kagan::person::PersonAction::from_click(event) {
                apply_built_in(action, cx);
            }
        });
    if built_in {
        reset = reset.disabled("Already using the built-in layout.");
    }
    let folder_focus = crate::design::tab_stop(window, cx, "layout-folder-focus");
    let mut folder = design::Button::secondary("layout-folder", "Open layouts folder")
        .focus(&folder_focus)
        .on_click(|_, _, cx| open_layouts_folder(cx));
    if crate::HostClient::global(cx).is_remote() {
        folder = folder
            .disabled("Layouts live on your computer; this window is connected to a remote host.");
    }
    let control = h_flex()
        .gap_sm(cx)
        .items_center()
        .child(trigger)
        .child(reset)
        .child(folder)
        .into_any_element();
    let mut item = row("layout-preset", "Layout preset", &note, control);
    item.keywords = "layout preset widths density sidebar drawer slots".into();
    item
}
