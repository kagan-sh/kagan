use std::path::PathBuf;

use gpui::{
    Anchor, AnyElement, App, ClickEvent, Context, DismissEvent, Edges, Entity, Focusable as _,
    InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Point, Role,
    StatefulInteractiveElement as _, Styled as _, Subscription, WeakEntity, Window, anchored,
    deferred, div, px,
};
use kg_kit::base::TextView;
use kg_kit::component::menu::{PopupMenu, PopupMenuItem};

use super::Kagan;
use crate::design::{SpaceStep, space};
use crate::kagan::controls::{control, menu_item};
use crate::ui_registry::Facts;

pub(in crate::kagan) struct LinkMenu {
    menu: Entity<PopupMenu>,
    at: Point<Pixels>,
    _dismiss: Subscription,
}

pub(crate) fn chat_links(view: TextView, kagan: &WeakEntity<Kagan>) -> TextView {
    let kagan = kagan.clone();
    view.on_link_click(move |url, event, window, cx| {
        kagan
            .update(cx, |kagan, cx| {
                kagan.activate_chat_link(url, event, window, cx)
            })
            .unwrap_or(false)
    })
}

pub(super) fn file_link_path(link: &str) -> Option<PathBuf> {
    let url = url::Url::parse(link).ok()?;
    if url.scheme() != "file" {
        return None;
    }
    if url
        .host_str()
        .is_some_and(|host| !host.is_empty() && !host.eq_ignore_ascii_case("localhost"))
    {
        return None;
    }
    url.to_file_path().ok()
}

pub(in crate::kagan) fn layer(kagan: &Kagan, cx: &App) -> Option<AnyElement> {
    let link = kagan.link_menu.as_ref()?;
    let popup = div()
        .id("chat-file-menu-layer")
        .absolute()
        .on_click(|_, _, cx| cx.stop_propagation())
        .child(control(
            "chat-file-menu",
            Facts {
                role: Role::Menu,
                ..Facts::button("File link")
            },
            link.menu.clone(),
        ));
    Some(
        div()
            .absolute()
            .inset_0()
            .child(deferred(
                anchored()
                    .position(link.at)
                    .anchor(Anchor::TopLeft)
                    .snap_to_window_with_margin(Edges::all(px(space(SpaceStep::Sm, cx))))
                    .child(popup),
            ))
            .into_any_element(),
    )
}

fn reveal_label() -> &'static str {
    if cfg!(target_os = "macos") {
        "Reveal in Finder"
    } else if cfg!(target_os = "windows") {
        "Show in Explorer"
    } else {
        "Show in File Manager"
    }
}

impl Kagan {
    pub(in crate::kagan) fn activate_chat_link(
        &mut self,
        link: &str,
        event: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(path) = file_link_path(link) {
            if event.is_secondary() {
                let at = event.mouse_position().unwrap_or_default();
                self.open_file_link_menu(path, at, window, cx);
                return true;
            }
            self.open_file_link(&path, window, cx);
            return true;
        }
        if event.is_secondary() {
            return false;
        }
        let in_tab = self.prefs.read(cx).chat_links_in_browser;
        self.open_link(link, in_tab, window, cx);
        true
    }

    fn open_file_link(
        &mut self,
        path: &std::path::Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if kg_core::preview_supports(path) {
            self.show_preview(None, path.display().to_string(), window, cx);
        } else {
            cx.open_with_system(path);
        }
    }

    fn open_file_link_menu(
        &mut self,
        path: PathBuf,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let previewable = kg_core::preview_supports(&path);
        let kagan = cx.entity().downgrade();
        let default = path.clone();
        let reveal = path.clone();
        let copied = path.display().to_string();
        let preview = path;
        let menu = PopupMenu::build(window, cx, move |menu, _, _| {
            let menu = if previewable {
                let kagan = kagan.clone();
                let preview = preview.display().to_string();
                menu.item(
                    PopupMenuItem::element(|_, _| {
                        menu_item("chat-file-open-preview", "Open in Preview")
                    })
                    .on_click(move |_, window, cx| {
                        let preview = preview.clone();
                        _ = kagan.update(cx, |this, cx| {
                            this.show_preview(None, preview, window, cx);
                        });
                    }),
                )
            } else {
                menu
            };
            menu.item(
                PopupMenuItem::element(|_, _| {
                    menu_item("chat-file-open-default", "Open with Default App")
                })
                .on_click(move |_, _, cx| cx.open_with_system(&default)),
            )
            .item(
                PopupMenuItem::element(|_, _| menu_item("chat-file-reveal", reveal_label()))
                    .on_click(move |_, _, cx| cx.reveal_path(&reveal)),
            )
            .item(
                PopupMenuItem::element(|_, _| menu_item("chat-file-copy-path", "Copy Path"))
                    .on_click(move |_, _, cx| {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(copied.clone()));
                    }),
            )
        });
        let dismiss = cx.subscribe_in(&menu, window, |this, _, _: &DismissEvent, _, cx| {
            this.link_menu = None;
            cx.notify();
        });
        menu.read(cx).focus_handle(cx).focus(window, cx);
        self.link_menu = Some(LinkMenu {
            menu,
            at,
            _dismiss: dismiss,
        });
        cx.notify();
    }
}
