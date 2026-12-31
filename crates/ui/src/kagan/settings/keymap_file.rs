use gpui::{
    App, Context, ElementId, Entity, IntoElement, ParentElement as _, PathPromptOptions, Role,
    Styled as _, Window, div, px,
};
use kg_domain::{KeyContext, KeymapOp, Op};
use kg_kit::component::ActiveTheme as _;

use super::Kagan;
use super::row::{Group, Row, group as row_group, row};
use crate::kagan::controls::{choice_button_above, choice_item, control, picked_path};
use crate::kagan::settings::keyboard::shortcut::button;
use crate::kagan::toast::state::Toast;
use crate::ui_registry::Facts;

fn context_picker(
    contexts: &Entity<ContextSelect>,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) -> gpui::AnyElement {
    let focus = crate::design::tab_stop(window, cx, "keymap-reset-context-focus");
    let selected = contexts.read(cx).selected;
    let shown = selected.map_or_else(
        || "Choose a context".to_owned(),
        |context| context.title().to_owned(),
    );
    let pick = contexts.clone();
    control(
        "keymap-reset-context-select",
        Facts {
            role: Role::ComboBox,
            focus: Some(focus.clone()),
            value: Some(shown.clone().into()),
            ..Facts::button("Context to reset")
        },
        choice_button_above(
            "keymap-reset-context-select",
            shown,
            &focus,
            crate::design::Height::Control,
            move |menu, _, _| {
                KeyContext::EDITABLE.into_iter().fold(
                    menu.scrollable(true)
                        .max_w(px(crate::design::geometry::forms::KEYMAP_MENU_WIDTH)),
                    |menu, context| {
                        let title = context.title();
                        let picked = pick.clone();
                        menu.item(
                            choice_item(
                                format!("keymap-context-{title}"),
                                title.to_owned(),
                                selected == Some(context),
                            )
                            .on_click(move |_, _, cx| {
                                picked.update(cx, |state, cx| {
                                    state.selected = Some(context);
                                    cx.notify();
                                });
                            }),
                        )
                    },
                )
            },
        ),
    )
    .into_any_element()
}

pub(super) fn group(window: &mut Window, cx: &mut Context<Kagan>) -> Group {
    let remote = crate::HostClient::global(cx).is_remote();
    let export = if remote {
        let focus = crate::design::tab_stop(window, cx, "shortcut-keymap-export-export-focus");
        crate::design::Button::quiet("shortcut-keymap-export-export", "Export…")
            .focus(&focus)
            .disabled("Keymap files live on your computer; this window controls a remote host.")
            .into_any_element()
    } else {
        button(
            "keymap-export",
            "export",
            "Export…",
            window,
            cx,
            move |_, _, cx| Kagan::export_keymap(cx),
        )
    };
    let import = if remote {
        let focus = crate::design::tab_stop(window, cx, "shortcut-keymap-import-import-focus");
        crate::design::Button::quiet("shortcut-keymap-import-import", "Import…")
            .focus(&focus)
            .disabled("Keymap files live on your computer; this window controls a remote host.")
            .into_any_element()
    } else {
        button(
            "keymap-import",
            "import",
            "Import…",
            window,
            cx,
            move |_, _, cx| Kagan::import_keymap(cx),
        )
    };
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
    let picker = context_picker(&contexts, window, cx);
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
        .gap(px(crate::design::space(crate::design::SpaceStep::Sm, cx)))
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

pub(super) fn notice(cx: &App) -> Option<Group> {
    let error = crate::HostClient::global(cx).keymap_error(cx)?;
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

#[derive(Default)]
pub(in crate::kagan) struct ContextSelect {
    selected: Option<KeyContext>,
}

fn context_state(window: &mut Window, cx: &mut Context<Kagan>) -> Entity<ContextSelect> {
    window.use_keyed_state(
        ElementId::Name("keymap-reset-context-state".into()),
        cx,
        |_, _| ContextSelect::default(),
    )
}

impl Kagan {
    fn keymap_toast(
        op: KeymapOp,
        say: impl FnOnce(Result<kg_domain::OpResult, kg_domain::OpError>) -> String + 'static,
        cx: &mut Context<Kagan>,
    ) {
        let op = Op::Keymap(op);
        let task = crate::kagan::dispatch::send(op, cx);
        cx.spawn(async move |this, cx| {
            let message = say(task.await);
            _ = this.update(cx, |this, cx| {
                this.show_toast(Toast::said(message), cx);
            });
        })
        .detach();
    }

    fn export_keymap(cx: &mut Context<Kagan>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Export keymap".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Some(folder) = picked_path(picked).await {
                _ = this.update(cx, |_, cx| Kagan::export_to(&folder, cx));
            }
        })
        .detach();
    }

    fn export_to(folder: &std::path::Path, cx: &mut Context<Kagan>) {
        let path = folder.join("keymap.json");
        Self::keymap_toast(
            KeymapOp::Export {
                path: Some(path.clone()),
            },
            move |result| match result {
                Ok(_) => format!("Keys exported to {}.", path.display()),
                Err(error) => error.to_string(),
            },
            cx,
        );
    }

    fn import_keymap(cx: &mut Context<Kagan>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Import keymap".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Some(file) = picked_path(picked).await {
                _ = this.update(cx, |_, cx| Kagan::import_from(&file, cx));
            }
        })
        .detach();
    }

    fn import_from(file: &std::path::Path, cx: &mut Context<Kagan>) {
        Self::keymap_toast(
            KeymapOp::Import {
                file: Some(file.to_owned()),
                force: false,
            },
            |result| match result {
                Ok(kg_domain::OpResult::Warnings(lines)) if lines.is_empty() => {
                    "No shortcut changed.".to_owned()
                }
                Ok(kg_domain::OpResult::Warnings(lines)) => {
                    format!("Imported {} shortcut changes.", lines.len())
                }
                Ok(_) => "Keymap imported.".to_owned(),
                Err(error) => error.to_string(),
            },
            cx,
        );
    }

    fn reset_keymap(cx: &mut Context<Kagan>) {
        Self::keymap_toast(
            KeymapOp::Reset { context: None },
            |result| match result {
                Ok(_) => "Every built-in shortcut uses its default key.".to_owned(),
                Err(error) => error.to_string(),
            },
            cx,
        );
    }

    fn reset_keymap_context(&mut self, contexts: &Entity<ContextSelect>, cx: &mut Context<Kagan>) {
        let context = contexts.read(cx).selected;
        let Some(context) = context else {
            self.show_toast(Toast::said("Choose a context first.".to_owned()), cx);
            return;
        };
        Self::keymap_toast(
            KeymapOp::Reset {
                context: Some(context),
            },
            move |result| match result {
                Ok(_) => format!("{} keys use their defaults.", context.title()),
                Err(error) => error.to_string(),
            },
            cx,
        );
    }
}
