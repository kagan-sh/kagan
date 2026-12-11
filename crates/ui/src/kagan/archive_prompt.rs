use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::v_flex;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, FocusHandle, InteractiveElement as _, IntoElement, KeyDownEvent,
    ParentElement as _, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    div, px,
};
use kg_domain::{Op, PreferenceOp, Thread, prefs};

use super::controls::confirm_footer;
use crate::kagan::Kagan;
use crate::kagan::dispatch;
use crate::theme::{SpaceStep, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

pub(super) fn confirm_archive(
    kagan: gpui_kit::WeakEntity<Kagan>,
    thread: &Thread,
    children: usize,
    from_row: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let title = SharedString::from(format!("Archive “{}”?", thread.title));
    let screen = thread.link == kg_domain::Link::Terminal;
    let prompt = cx.new(|cx| ArchivePrompt {
        title: title.clone(),
        children,
        screen,
        dont_ask: false,
        focus: cx.focus_handle().tab_stop(true).tab_index(1),
    });
    let focus = cx.focus_handle().tab_stop(true);
    let shown = prompt.clone();
    let read = prompt.clone();
    let id = thread.id.clone();
    let footer_focus = focus.clone();
    window.open_alert_dialog(cx, move |dialog, _, cx| {
        let kagan = kagan.clone();
        let id = id.clone();
        let read = read.clone();
        dialog
            .title(title.clone())
            .description(shown.clone())
            .footer(confirm_footer(
                "archive",
                "Archive",
                &footer_focus,
                cx.theme().primary,
                cx.theme().primary_foreground,
                cx,
            ))
            .on_ok(move |_, _window, cx| {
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
                        kagan.archive_now(&thread, from_row, cx);
                    }
                });
                true
            })
    });
    // The Archive button holds the keyboard so Enter archives; Tab reaches the check box.
    window.focus(&focus, cx);
}

pub(crate) fn archive_line(children: usize) -> String {
    match children {
        1 => "Also archives 1 child thread.".to_owned(),
        children => format!("Also archives {children} child threads."),
    }
}

// A terminal thread's screen is released with its program, so the question says so.
pub(crate) const SCREEN_LOST: &str = "Its screen will not come back.";

struct ArchivePrompt {
    title: SharedString,
    children: usize,
    screen: bool,
    dont_ask: bool,
    focus: FocusHandle,
}

impl gpui_kit::Render for ArchivePrompt {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let line = archive_line(self.children);
        let said = if self.screen {
            format!("{line} {SCREEN_LOST}")
        } else {
            line.clone()
        };
        // The kit draws the question as the dialog's title; the body states it too, so `kg ui` and
        // a reader meet the dialog's name inside it rather than an unnamed box.
        let mut facts = Facts::label(self.title.clone(), said);
        facts.role = Role::Group;
        v_flex()
            .id("archive-prompt")
            .ui_observe_as(facts)
            .gap(px(space(SpaceStep::Sm, cx)))
            .child(
                div()
                    .id("archive-children")
                    .ui_container()
                    .aria_label(line.clone())
                    .child(line),
            )
            .when(self.screen, |body| {
                body.child(
                    div()
                        .id("archive-screen")
                        .ui_container()
                        .aria_label(SCREEN_LOST)
                        .child(SCREEN_LOST),
                )
            })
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
                    .h_6()
                    .flex()
                    .items_center()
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
