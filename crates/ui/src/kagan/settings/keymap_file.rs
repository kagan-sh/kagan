use gpui_kit::{Context, PathPromptOptions, Window};
use kg_core::Workspace;
use kg_domain::{KeymapOp, Op};

use super::Kagan;
use super::keyboard::button;
use super::row::{Group, group as row_group, row};
use crate::kagan::toast::Toast;

pub(super) fn group(window: &mut Window, cx: &mut Context<Kagan>) -> Group {
    let export = button(
        "keymap-export",
        "export",
        "Export…",
        window,
        cx,
        move |_, window, cx| Kagan::export_keymap(window, cx),
    );
    let import = button(
        "keymap-import",
        "import",
        "Import…",
        window,
        cx,
        move |_, window, cx| Kagan::import_keymap(window, cx),
    );
    let reset = button(
        "keymap-reset",
        "reset",
        "Reset all",
        window,
        cx,
        move |_, _, cx| Kagan::reset_keymap(cx),
    );
    row_group(
        "keymap-file",
        "Keymap file",
        vec![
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
                "Drop every saved key and use the defaults.",
                reset,
            ),
        ],
    )
}

impl Kagan {
    fn export_keymap(window: &mut Window, cx: &mut Context<Kagan>) {
        let _ = window;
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

    fn import_keymap(window: &mut Window, cx: &mut Context<Kagan>) {
        let _ = window;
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
                Ok(_) => "Every shortcut uses its default key.".to_owned(),
                Err(error) => error.to_string(),
            };
            _ = this.update(cx, |this, cx| {
                this.show_toast(Toast::said(message), cx);
            });
        })
        .detach();
    }
}
