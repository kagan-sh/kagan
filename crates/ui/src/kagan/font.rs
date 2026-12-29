use super::{Kagan, layout};
use crate::kagan::actions::{ActualSize, Bigger, Smaller};
use crate::kagan::screen::state::Shown;
use crate::kagan::toast::state::Toast;

use gpui::{Context, Subscription, Window};

pub(super) fn bigger(kagan: &mut Kagan, _: &Bigger, _: &mut Window, cx: &mut Context<Kagan>) {
    change_terminal_size(kagan, kagan.terminal_font_size.saturating_add(1), cx);
}

pub(super) fn smaller(kagan: &mut Kagan, _: &Smaller, _: &mut Window, cx: &mut Context<Kagan>) {
    change_terminal_size(kagan, kagan.terminal_font_size.saturating_sub(1), cx);
}

pub(super) fn actual_size(
    kagan: &mut Kagan,
    _: &ActualSize,
    _: &mut Window,
    cx: &mut Context<Kagan>,
) {
    change_terminal_size(kagan, kg_domain::prefs::TERMINAL_FONT_DEFAULT, cx);
}

pub(super) fn theme_paint(cx: &mut Context<Kagan>) -> Subscription {
    cx.observe(&crate::theme::ThemeState::global(cx), |_, _, cx| {
        #[cfg(feature = "desktop")]
        super::web_panel::repaint(cx);
        cx.notify();
    })
}

pub(super) fn theme_notice(cx: &mut Context<Kagan>) -> Subscription {
    let theme = crate::theme::ThemeState::global(cx);
    cx.subscribe(&theme, |this, _, notice: &crate::theme::Notice, cx| {
        this.show_toast(Toast::said(notice.0.clone()), cx);
    })
}
pub(super) fn apply_terminal_size(kagan: &mut Kagan, size: u8, cx: &mut Context<Kagan>) {
    kagan.terminal_font_size = size;
    if let Shown::Thread(view) = kagan.screen.shown() {
        view.update(cx, |view, cx| view.set_font_size(size, cx));
    }
    kagan.tabs.set_font_size(size, cx);
}

pub(super) fn change_terminal_size(kagan: &mut Kagan, size: u8, cx: &mut Context<Kagan>) {
    let size = size.clamp(
        kg_domain::prefs::TERMINAL_FONT_MIN,
        kg_domain::prefs::TERMINAL_FONT_MAX,
    );
    kagan.terminal_font_epoch = kagan.terminal_font_epoch.wrapping_add(1);
    apply_terminal_size(kagan, size, cx);
    layout::save(kg_domain::prefs::TERMINAL_FONT_SIZE, size, cx);
}

pub(super) fn load_terminal_size(kagan: &mut Kagan, cx: &mut Context<Kagan>) {
    kagan.terminal_font_epoch = kagan.terminal_font_epoch.wrapping_add(1);
    let epoch = kagan.terminal_font_epoch;
    let read = layout::read::<u8>(kg_domain::prefs::TERMINAL_FONT_SIZE, cx);
    cx.spawn(async move |this, cx| {
        let size = read
            .await
            .ok()
            .flatten()
            .unwrap_or(kg_domain::prefs::TERMINAL_FONT_DEFAULT)
            .clamp(
                kg_domain::prefs::TERMINAL_FONT_MIN,
                kg_domain::prefs::TERMINAL_FONT_MAX,
            );
        _ = this.update(cx, |this, cx| {
            if this.terminal_font_epoch == epoch {
                apply_terminal_size(this, size, cx);
            }
        });
    })
    .detach();
}
