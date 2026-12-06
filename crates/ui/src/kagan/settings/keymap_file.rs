use gpui_kit::component::searchable_list::{SearchableListItem, SearchableVec};
use gpui_kit::component::select::{Select, SelectState};
use gpui_kit::component::{ActiveTheme as _, Sizable as _};
use gpui_kit::{
    App, Context, ElementId, Entity, IntoElement, ParentElement as _, PathPromptOptions, Role,
    SharedString, Styled as _, Window, div, px,
};
use kg_core::Workspace;
use kg_domain::{KeyContext, KeymapOp, Op};

use super::Kagan;
use super::keyboard::button;
use super::row::{Group, Row, group as row_group, row};
use crate::kagan::controls::control;
use crate::kagan::toast::Toast;
use crate::ui_registry::Facts;

pub(super) fn group(window: &mut Window, cx: &mut Context<Kagan>) -> Group {
    let export = button(
        "keymap-export",
        "export",
        "Export…",
        window,
        cx,
        move |_, _, cx| Kagan::export_keymap(cx),
    );
    let import = button(
        "keymap-import",
        "import",
        "Import…",
        window,
        cx,
        move |_, _, cx| Kagan::import_keymap(cx),
    );
    let reset = button(
        "keymap-reset",
        "reset",
        "Reset all",
        window,
        cx,
        move |_, _, cx| Kagan::reset_keymap(cx),
    );
    let contexts = context_state(window, cx);
    let chosen = contexts.clone();
    let picker = Select::new(&contexts)
        .id("keymap-reset-context-select-input")
        .small()
        .menu_width(px(200.))
        .placeholder("Choose a context")
        .accessibility_label("Context to reset");
    let picker = control(
        "keymap-reset-context-select",
        Facts {
            role: Role::ComboBox,
            ..Facts::button("Context to reset")
        },
        picker,
    );
    let reset_context = button(
        "keymap-reset-context",
        "reset",
        "Reset",
        window,
        cx,
        move |this, _, cx| Kagan::reset_keymap_context(this, &chosen, cx),
    );
    let control = div()
        .flex()
        .items_center()
        .gap(px(8.))
        .child(picker)
        .child(reset_context)
        .into_any_element();
    let rows = vec![
        row(
            "keymap-export",
            "Export keymap…",
            "Write this machine's keys to keymap.json in a folder you pick.",
            export,
        ),
        row(
            "keymap-import",
            "Import keymap…",
            "Replace every saved key from a keymap.json file.",
            import,
        ),
        row(
            "keymap-reset",
            "Reset all keys",
            "Drop every saved built-in key and use the defaults. A plugin command's key is changed or removed on its own row.",
            reset,
        ),
        row(
            "keymap-reset-context",
            "Reset this context",
            "Choose a context, then drop its saved keys and use the defaults.",
            control,
        ),
    ];
    row_group("keymap-file", "Keymap file", rows)
}

/// A damaged file is reported above the shortcuts it did not load, where the person looks first.
pub(super) fn notice(cx: &App) -> Option<Group> {
    let error = Workspace::global(cx).read(cx).keymap_error()?.to_owned();
    Some(row_group(
        "keymap-error",
        "Keymap",
        vec![unreadable(&error, cx)],
    ))
}

fn unreadable(error: &str, cx: &App) -> Row {
    let note = format!(
        "{error} The defaults or the last keys kagan read are in use. Fix or delete the file."
    );
    let mut row = row(
        "keymap-unreadable",
        "Keymap file could not be read",
        &note,
        div().into_any_element(),
    );
    row.note_content = Some(
        div()
            .text_color(cx.theme().danger)
            .child(note)
            .into_any_element(),
    );
    row
}

/// One choice in the reset picker: the context the person wants back to its defaults.
pub(in crate::kagan) type ContextSelect = SelectState<SearchableVec<ContextItem>>;

#[derive(Clone)]
pub(in crate::kagan) struct ContextItem {
    value: KeyContext,
    title: SharedString,
}

impl SearchableListItem for ContextItem {
    type Value = KeyContext;

    fn title(&self) -> SharedString {
        self.title.clone()
    }

    fn value(&self) -> &KeyContext {
        &self.value
    }
}

pub(super) fn context_items() -> Vec<ContextItem> {
    KeyContext::EDITABLE
        .into_iter()
        .map(|context| ContextItem {
            value: context,
            title: SharedString::from(context.title()),
        })
        .collect()
}

/// The picker's state lives with the window page, so leaving Settings drops the choice.
fn context_state(window: &mut Window, cx: &mut Context<Kagan>) -> Entity<ContextSelect> {
    window.use_keyed_state(
        ElementId::Name("keymap-reset-context-state".into()),
        cx,
        |window, cx| SelectState::new(SearchableVec::new(context_items()), None, window, cx),
    )
}

impl Kagan {
    fn export_keymap(cx: &mut Context<Kagan>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Export keymap".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            let Some(folder) = paths.into_iter().next() else {
                return;
            };
            _ = this.update(cx, |_, cx| Kagan::export_to(&folder, cx));
        })
        .detach();
    }

    fn export_to(folder: &std::path::Path, cx: &mut Context<Kagan>) {
        let path = folder.join("keymap.json");
        let task = Workspace::dispatch(
            Op::Keymap(KeymapOp::Export {
                path: Some(path.clone()),
            }),
            cx,
        );
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let message = match result {
                Ok(_) => format!("Keys exported to {}.", path.display()),
                Err(error) => error.to_string(),
            };
            _ = this.update(cx, |this, cx| {
                this.show_toast(Toast::said(message), cx);
            });
        })
        .detach();
    }

    fn import_keymap(cx: &mut Context<Kagan>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Import keymap".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            let Some(file) = paths.into_iter().next() else {
                return;
            };
            _ = this.update(cx, |_, cx| Kagan::import_from(&file, cx));
        })
        .detach();
    }

    fn import_from(file: &std::path::Path, cx: &mut Context<Kagan>) {
        let task = Workspace::dispatch(
            Op::Keymap(KeymapOp::Import {
                file: Some(file.to_owned()),
                force: false,
            }),
            cx,
        );
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let message = match result {
                Ok(kg_domain::OpResult::Warnings(lines)) if lines.is_empty() => {
                    "No shortcut changed.".to_owned()
                }
                Ok(kg_domain::OpResult::Warnings(lines)) => {
                    format!("Imported {} shortcut changes.", lines.len())
                }
                Ok(_) => "Keymap imported.".to_owned(),
                Err(error) => error.to_string(),
            };
            _ = this.update(cx, |this, cx| {
                this.show_toast(Toast::said(message), cx);
            });
        })
        .detach();
    }

    fn reset_keymap(cx: &mut Context<Kagan>) {
        let task = Workspace::dispatch(Op::Keymap(KeymapOp::Reset { context: None }), cx);
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let message = match result {
                Ok(_) => "Every built-in shortcut uses its default key.".to_owned(),
                Err(error) => error.to_string(),
            };
            _ = this.update(cx, |this, cx| {
                this.show_toast(Toast::said(message), cx);
            });
        })
        .detach();
    }

    fn reset_keymap_context(&mut self, contexts: &Entity<ContextSelect>, cx: &mut Context<Kagan>) {
        let context = contexts.read(cx).selected_value().copied();
        let Some(context) = context else {
            self.show_toast(Toast::said("Choose a context first.".to_owned()), cx);
            return;
        };
        let task = Workspace::dispatch(
            Op::Keymap(KeymapOp::Reset {
                context: Some(context),
            }),
            cx,
        );
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let message = match result {
                Ok(_) => format!("{} keys use their defaults.", context.title()),
                Err(error) => error.to_string(),
            };
            _ = this.update(cx, |this, cx| {
                this.show_toast(Toast::said(message), cx);
            });
        })
        .detach();
    }
}
