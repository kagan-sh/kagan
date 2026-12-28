use crate::updater::Updater;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, ClipboardItem, ElementId, FontWeight, Global, InteractiveElement as _,
    IntoElement, ParentElement as _, Role, SharedString, Styled as _, Window, actions, div, px,
};
use kg_domain::{InstallKind, InstallWhen, UpdateState};
use kg_kit::base::TextView;
use kg_kit::base::actions::Confirm;
use kg_kit::component::scroll::ScrollableElement as _;
use kg_kit::component::{
    ActiveTheme as _, Icon, IconName, Sizable as _, WindowExt as _, h_flex, v_flex,
};

use super::Toast;
use crate::HostClient;
use crate::design::{self, SpaceStep, TypeScale as _, alpha, geometry, radius, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

actions!(kagan, [CheckForUpdates, WhatsNew]);

pub(super) const BREW: &str = "brew upgrade --cask kagan";
const NOT_NOW: &str = "Not now";
const AT_QUIT: &str = "At quit";
const RESTART: &str = "Restart & install";
const COPY_BREW: &str = "Copy brew command";
const FULL_NOTES: &str = "Full release notes";
const FULL_NOTES_LINK: &str = "Full release notes ↗";
const GOT_IT: &str = "Got it";

struct Hidden(String);
impl Global for Hidden {}
struct WhatsNewOffered;
impl Global for WhatsNewOffered {}

pub(super) fn bind(cx: &mut App) {
    cx.on_action(|_: &CheckForUpdates, cx| check(cx));
}

pub(super) fn check(cx: &mut App) {
    if cx.has_global::<Hidden>() {
        cx.remove_global::<Hidden>();
    }
    let task = Updater::global(cx).update(cx, Updater::check);
    cx.spawn(async move |cx| {
        let result = task.await;
        cx.update(|cx| {
            let updater = Updater::global(cx);
            let read = updater.read(cx);
            let message = match &result {
                Ok(()) if matches!(read.state(), UpdateState::Current) => {
                    Some(format!("kagan {} is the newest version.", read.version()))
                }
                Err(error) => Some(format!("Could not check for updates: {error}")),
                Ok(()) => None,
            };
            if let Some(message) = message {
                say(message, cx);
            }
        });
    })
    .detach();
}

fn copy_brew(cx: &mut App) {
    cx.write_to_clipboard(ClipboardItem::new_string(BREW.into()));
    say("Copied.".into(), cx);
}

fn say(message: String, cx: &mut App) {
    if let Some((_, kagan)) = super::front(cx) {
        kagan.update(cx, |kagan, cx| kagan.show_toast(Toast::said(message), cx));
    }
}

pub(super) fn progress_sentence(state: &UpdateState) -> Option<String> {
    match state {
        UpdateState::Downloading { version } => Some(format!("Downloading kagan {version}…")),
        UpdateState::Ready {
            version,
            at_quit: true,
            ..
        } => Some(format!("kagan {version} installs when kagan quits.")),
        UpdateState::Ready { version, .. } => Some(format!("kagan {version} is ready to install.")),
        _ => None,
    }
}

pub(super) fn hidden(cx: &App) -> Option<String> {
    cx.try_global::<Hidden>().map(|hidden| hidden.0.clone())
}

pub(super) fn whats_new_action(window: &mut Window, cx: &mut App) {
    cx.set_global(WhatsNewOffered);
    open_whats_new(window, cx);
}

pub(super) fn offer_whats_new(window: &mut Window, cx: &mut App) {
    if cx.has_global::<WhatsNewOffered>() {
        return;
    }
    if !Updater::global(cx).read(cx).whats_new_pending() {
        return;
    }
    cx.set_global(WhatsNewOffered);
    window.defer(cx, open_whats_new);
}

fn modal_title(
    modal_id: &'static str,
    title_id: &'static str,
    title: SharedString,
    status_id: &'static str,
    status: SharedString,
    cx: &App,
) -> AnyElement {
    h_flex()
        .id(ElementId::Name(modal_id.into()))
        .ui_observe_as(Facts {
            role: Role::Group,
            name: title.clone(),
            value: Some(title.clone()),
            ..Facts::button(title.clone())
        })
        .w_full()
        .items_center()
        .justify_between()
        .gap(px(space(SpaceStep::Sm, cx)))
        .child(
            div()
                .id(ElementId::Name(title_id.into()))
                .ui_observe_as(Facts::label(title.clone(), title.clone()))
                .min_w_0()
                .type_title(cx)
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        )
        .child(
            div()
                .id(ElementId::Name(status_id.into()))
                .ui_observe_as(Facts {
                    role: Role::Status,
                    name: "Update status".into(),
                    value: Some(status.clone()),
                    ..Facts::button(status.clone())
                })
                .flex_shrink_0()
                .rounded_full()
                .border_1()
                .border_color(cx.theme().border)
                .bg(cx.theme().secondary)
                .px(px(space(SpaceStep::Sm, cx)))
                .py(px(space(SpaceStep::Xs, cx)))
                .type_caption(cx)
                .text_color(cx.theme().secondary_foreground)
                .child(status),
        )
        .into_any_element()
}

fn subtitle_line(id: &'static str, text: SharedString, cx: &App) -> AnyElement {
    div()
        .id(ElementId::Name(id.into()))
        .ui_observe_as(Facts::label("Versions", text.clone()))
        .type_caption(cx)
        .text_color(cx.theme().muted_foreground)
        .child(text)
        .into_any_element()
}

fn warning_banner(id: &'static str, warning: SharedString, cx: &App) -> AnyElement {
    h_flex()
        .id(ElementId::Name(id.into()))
        .ui_observe_as(Facts {
            role: Role::Status,
            name: "Running programs".into(),
            value: Some(warning.clone()),
            ..Facts::button(warning.clone())
        })
        .w_full()
        .items_start()
        .gap(px(space(SpaceStep::Xs, cx)))
        .rounded(px(radius(cx)))
        .border_1()
        .border_color(cx.theme().warning.opacity(alpha::BANNER_EDGE))
        .bg(cx.theme().warning.opacity(alpha::BANNER_FILL))
        .px(px(space(SpaceStep::Sm, cx)))
        .py(px(space(SpaceStep::Xs, cx)))
        .child(
            Icon::new(IconName::TriangleAlert)
                .xsmall()
                .text_color(cx.theme().warning),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .type_caption(cx)
                .text_color(cx.theme().warning)
                .child(warning),
        )
        .into_any_element()
}

fn notes_body(
    id: &'static str,
    warning_id: &'static str,
    markdown: Option<&str>,
    fallback: &str,
    warning: Option<&str>,
    cx: &App,
) -> AnyElement {
    let text = markdown.unwrap_or(fallback);
    let content = v_flex()
        .id(ElementId::Name(id.into()))
        .ui_observe_as(Facts {
            role: Role::Group,
            name: "Release notes".into(),
            value: Some(text.to_owned().into()),
            ..Facts::button("Release notes")
        })
        .w_full()
        .gap(px(space(SpaceStep::Sm, cx)))
        .when_some(warning.map(SharedString::from), |body, warning| {
            body.child(warning_banner(warning_id, warning, cx))
        })
        .child(
            TextView::markdown(format!("{id}-text"), text.to_owned())
                .markdown_breaks()
                .style(design::prose::style(design::prose::Blocks::Box, cx))
                .selectable(true)
                .on_link_click(|url: &SharedString, event, _, cx| {
                    if event.is_secondary() {
                        return false;
                    }
                    if url.starts_with("https://") || url.starts_with("http://") {
                        cx.open_url(url);
                        return true;
                    }
                    false
                }),
        );
    div()
        .id(ElementId::Name(format!("{id}-scroll").into()))
        .w_full()
        .max_h(px(geometry::update::NOTES_MAX_HEIGHT))
        .overflow_y_scrollbar()
        .child(content)
        .into_any_element()
}

fn modal_footer(link: AnyElement, buttons: Vec<AnyElement>, cx: &App) -> AnyElement {
    h_flex()
        .w_full()
        .items_center()
        .justify_between()
        .gap(px(space(SpaceStep::Sm, cx)))
        .child(link)
        .child(
            h_flex()
                .items_center()
                .gap(px(space(SpaceStep::Sm, cx)))
                .children(buttons),
        )
        .into_any_element()
}

fn confirm(window: &mut Window, cx: &mut App) {
    window.dispatch_action(Box::new(Confirm { secondary: false }), cx);
}

fn update_title(version: &str, ready: bool) -> String {
    if ready {
        format!("kagan {version} is ready to install")
    } else {
        format!("kagan {version} is available")
    }
}

fn update_subtitle(current: &str, version: &str, signed: bool) -> String {
    if signed {
        format!("v{current} → v{version} · Signed release notes")
    } else {
        format!("v{current} → v{version}")
    }
}

fn status_label(ready: bool) -> &'static str {
    if ready {
        "Update ready"
    } else {
        "Update available"
    }
}

fn hide_offer(cx: &mut App) {
    let updater = Updater::global(cx);
    let version = match updater.read(cx).state() {
        UpdateState::Available { version, .. } | UpdateState::Ready { version, .. } => {
            version.clone()
        }
        _ => return,
    };
    cx.set_global(Hidden(version));
    cx.refresh_windows();
}

fn update_buttons(kind: InstallKind, at_quit: bool, notes_url: SharedString) -> Vec<AnyElement> {
    let mut buttons = vec![
        design::Button::secondary("update-hide", NOT_NOW)
            .on_click(|_, window, cx| {
                hide_offer(cx);
                confirm(window, cx);
            })
            .into_any_element(),
    ];
    if kind.replaces_itself() {
        if !at_quit {
            buttons.push(
                design::Button::secondary("update-later", AT_QUIT)
                    .on_click(|_, window, cx| {
                        crate::kagan::person::with_person_action(|action| {
                            later(action, cx);
                        });
                        confirm(window, cx);
                    })
                    .into_any_element(),
            );
        }
        buttons.push(
            design::Button::primary("update-install", RESTART)
                .on_click(|_, window, cx| {
                    crate::kagan::person::with_person_action(|action| {
                        install(action, cx);
                    });
                    confirm(window, cx);
                })
                .into_any_element(),
        );
    } else if kind == InstallKind::Homebrew {
        buttons.push(
            design::Button::primary("update-copy", COPY_BREW)
                .on_click(|_, window, cx| {
                    copy_brew(cx);
                    confirm(window, cx);
                })
                .into_any_element(),
        );
    } else {
        buttons.push(
            design::Button::primary("update-notes-primary", FULL_NOTES)
                .on_click(move |_, window, cx| {
                    cx.open_url(&notes_url);
                    confirm(window, cx);
                })
                .into_any_element(),
        );
    }
    buttons
}

pub(super) fn open_update(window: &mut Window, cx: &mut App) {
    let (version, notes, notes_markdown, ready, at_quit, current, kind) = {
        let updater = Updater::global(cx);
        let updater = updater.read(cx);
        match updater.state() {
            UpdateState::Available {
                version,
                notes,
                notes_markdown,
            } => (
                version.clone(),
                notes.clone(),
                notes_markdown.clone(),
                false,
                false,
                updater.version(),
                updater.kind(),
            ),
            UpdateState::Ready {
                version,
                notes,
                notes_markdown,
                at_quit,
            } => (
                version.clone(),
                notes.clone(),
                notes_markdown.clone(),
                true,
                at_quit,
                updater.version(),
                updater.kind(),
            ),
            _ => return,
        }
    };
    let notes_markdown = notes_markdown
        .map(|markdown| markdown.trim().to_owned())
        .filter(|markdown| !markdown.is_empty());
    let title = SharedString::from(update_title(&version, ready));
    let subtitle = SharedString::from(update_subtitle(
        &current,
        &version,
        notes_markdown.is_some(),
    ));
    let status = SharedString::from(status_label(ready));
    let notes_url = SharedString::from(notes.clone());
    let fallback = SharedString::from(format!("Read the [full release notes]({notes}) on GitHub."));
    let running = HostClient::global(cx).running_programs(cx);
    let warning = (kind.replaces_itself() && running > 0)
        .then(|| SharedString::from(super::quit::consequence(running)));
    window.open_alert_dialog(cx, move |dialog, _, cx| {
        let title = title.clone();
        let subtitle = subtitle.clone();
        let status = status.clone();
        let notes_markdown = notes_markdown.clone();
        let fallback = fallback.clone();
        let warning = warning.clone();
        let link_url = notes_url.clone();
        let button_url = notes_url.clone();
        dialog
            .width(px(geometry::update::MODAL_WIDTH))
            .centered()
            .title(modal_title(
                "update-modal",
                "update-title",
                title,
                "update-status",
                status,
                cx,
            ))
            .description(subtitle_line("update-subtitle", subtitle, cx))
            .child(notes_body(
                "update-body",
                "update-warning",
                notes_markdown.as_deref(),
                &fallback,
                warning.as_deref(),
                cx,
            ))
            .footer(modal_footer(
                design::Button::link("update-notes", FULL_NOTES_LINK)
                    .on_click(move |_, _, cx| cx.open_url(&link_url))
                    .into_any_element(),
                update_buttons(kind, at_quit, button_url),
                cx,
            ))
    });
}

pub(super) fn open_whats_new(window: &mut Window, cx: &mut App) {
    let updater = Updater::global(cx);
    let (version, markdown, url) = if let Some(notes) = updater.read(cx).whats_new() {
        let url = format!("{}/releases/tag/v{}", crate::about::REPO, notes.version);
        (notes.version, Some(notes.markdown), url)
    } else {
        let version = updater.read(cx).version();
        let url = format!("{}/releases/tag/v{}", crate::about::REPO, version);
        (version, None, url)
    };
    let title = SharedString::from(format!("What's new in {version}"));
    let subtitle = SharedString::from(if markdown.is_some() {
        "Signed release notes"
    } else {
        "Release notes on GitHub"
    });
    let badge = SharedString::from("Just installed");
    let url = SharedString::from(url);
    let fallback = SharedString::from(format!(
        "Release notes for kagan {version} are on [GitHub]({url})."
    ));
    window.open_alert_dialog(cx, move |dialog, _, cx| {
        let title = title.clone();
        let subtitle = subtitle.clone();
        let badge = badge.clone();
        let markdown = markdown.clone();
        let fallback = fallback.clone();
        let link_url = url.clone();
        let close = updater.clone();
        dialog
            .width(px(geometry::update::MODAL_WIDTH))
            .centered()
            .title(modal_title(
                "whats-new-modal",
                "whats-new-title",
                title,
                "whats-new-badge",
                badge,
                cx,
            ))
            .description(subtitle_line("whats-new-subtitle", subtitle, cx))
            .child(notes_body(
                "whats-new-body",
                "whats-new-warning",
                markdown.as_deref(),
                &fallback,
                None,
                cx,
            ))
            .footer(modal_footer(
                design::Button::link("whats-new-notes", FULL_NOTES_LINK)
                    .on_click(move |_, _, cx| cx.open_url(&link_url))
                    .into_any_element(),
                vec![
                    design::Button::primary("whats-new-done", GOT_IT)
                        .on_click(|_, window, cx| confirm(window, cx))
                        .into_any_element(),
                ],
                cx,
            ))
            .on_close(move |_, _, cx| {
                close.update(cx, Updater::mark_whats_new_seen);
            })
    });
}

fn later(_action: &crate::kagan::PersonAction, cx: &mut App) {
    let download =
        Updater::global(cx).update(cx, |updater, cx| updater.download(InstallWhen::AtQuit, cx));
    cx.spawn(async move |cx| {
        if let Err(error) = download.await {
            cx.update(|cx| say(format!("Could not install the update: {error}"), cx));
        }
    })
    .detach();
}

fn install(_action: &crate::kagan::PersonAction, cx: &mut App) {
    let updater = Updater::global(cx);
    let download = updater.update(cx, |updater, cx| {
        if matches!(updater.state(), UpdateState::Ready { .. }) {
            gpui::Task::ready(Ok(()))
        } else {
            updater.download(InstallWhen::Now, cx)
        }
    });
    cx.spawn(async move |cx| {
        let installed = async {
            download.await?;
            updater.update(cx, Updater::replace).await
        }
        .await;
        cx.update(|cx| match installed {
            Ok(()) => super::quit::accept(cx),
            Err(error) => say(format!("Could not install the update: {error}"), cx),
        });
    })
    .detach();
}

#[cfg(test)]
#[path = "update_test.rs"]
mod tests;
