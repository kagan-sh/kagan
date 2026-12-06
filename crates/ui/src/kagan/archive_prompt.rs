use gpui_kit::base::actions::{Cancel, Confirm};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::v_flex;
use gpui_kit::{
    App, AppContext as _, Context, FocusHandle, InteractiveElement as _, IntoElement, KeyDownEvent,
    ParentElement as _, Role, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use kg_domain::{Op, PreferenceOp, Thread, prefs};

use crate::kagan::Kagan;
use crate::kagan::dispatch;
use crate::theme::{SpaceStep, TypeScale as _, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

pub(super) fn confirm_archive(
    kagan: gpui_kit::WeakEntity<Kagan>,
    thread: &Thread,
    children: usize,
    window: &mut Window,
    cx: &mut App,
) {
    let prompt = cx.new(|cx| ArchivePrompt {
        children,
        dont_ask: false,
        focus: cx.focus_handle().tab_stop(true).tab_index(1),
    });
    let focus = cx.focus_handle().tab_stop(true);
    let shown = prompt.clone();
    let read = prompt.clone();
    let id = thread.id.clone();
    let title = thread.title.clone();
    let footer_focus = focus.clone();
    window.open_alert_dialog(cx, move |dialog, _, cx| {
        let kagan = kagan.clone();
        let id = id.clone();
        let read = read.clone();
        dialog
            .title(format!("Archive “{title}”?"))
            .description(shown.clone())
            .footer(archive_footer(&footer_focus, cx))
            .on_ok(move |_, window, cx| {
                if read.read(cx).dont_ask {
                    dispatch::logged(
                        Op::Preference(PreferenceOp::Set {
                            key: prefs::CONFIRM_ARCHIVE.into(),
                            value: serde_json::Value::Bool(false),
                        }),
                        cx,
                    );
                }
                _ = kagan.update(cx, |kagan, cx| {
                    if let Some(thread) = kagan.record(&id, cx).cloned() {
                        kagan.archive_now(&thread, window, cx);
                    }
                });
                true
            })
    });
    // The Archive button holds the keyboard so Enter archives; Tab reaches the check box.
    window.focus(&focus, cx);
}

fn archive_footer(focus: &FocusHandle, cx: &App) -> DialogFooter {
    let archive = div()
        .id("archive-confirm")
        .ui_observe_as(Facts {
            focus: Some(focus.clone()),
            ..Facts::button("Archive")
        })
        .track_focus(focus)
        .h_6()
        .min_w(px(80.))
        .px_2()
        .flex()
        .items_center()
        .justify_center()
        .rounded(cx.theme().radius)
        .bg(cx.theme().primary)
        .text_color(cx.theme().primary_foreground)
        .type_body(cx)
        // The ring token is the fill, so the label's colour is the line that shows on it.
        .focus(|archive| {
            archive
                .border_1()
                .border_color(cx.theme().primary_foreground)
        })
        .child("Archive")
        .on_click(|_, window, cx| {
            window.dispatch_action(Box::new(Confirm { secondary: false }), cx);
        });
    let cancel = div()
        .id("archive-cancel")
        .ui_observe_as(Facts::button("Cancel"))
        .child(
            Button::new("button-archive-cancel")
                .small()
                .outline()
                .label("Cancel")
                .on_click(|_, window, cx| {
                    window.dispatch_action(Box::new(Cancel), cx);
                }),
        );
    DialogFooter::new().child(cancel).child(archive)
}

pub(crate) fn archive_line(children: usize) -> String {
    match children {
        1 => "Also archives 1 child thread.".to_owned(),
        children => format!("Also archives {children} child threads."),
    }
}

struct ArchivePrompt {
    children: usize,
    dont_ask: bool,
    focus: FocusHandle,
}

impl gpui_kit::Render for ArchivePrompt {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let line = archive_line(self.children);
        v_flex()
            .gap(px(space(SpaceStep::Sm, cx)))
            .child(
                div()
                    .id("archive-children")
                    .ui_container()
                    .aria_label(line.clone())
                    .child(line),
            )
            .child(
                div()
                    .id("archive-dont-ask")
                    .self_start()
                    .ui_observe_as(Facts {
                        focus: Some(self.focus.clone()),
                        role: Role::CheckBox,
                        selected: Some(self.dont_ask),
                        ..Facts::button("Don’t ask again")
                    })
                    .track_focus(&self.focus)
                    .tab_stop(true)
                    .focus(|row| row.border_1().border_color(cx.theme().ring))
                    .rounded(cx.theme().radius)
                    .px_1()
                    .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                        if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                            this.dont_ask = !this.dont_ask;
                            cx.stop_propagation();
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.dont_ask = !this.dont_ask;
                        cx.notify();
                    }))
                    .child(
                        Checkbox::new("archive-dont-ask-box")
                            .label("Don’t ask again")
                            .checked(self.dont_ask)
                            .tab_stop(false),
                    ),
            )
    }
}
