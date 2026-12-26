use crate::kagan::chat::view::ChatView;
use crate::kagan::start::state::Reuse;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    Action, AnyElement, App, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    px,
};
use kg_core::Color;
use kg_domain::ThreadId;
use kg_kit::component::ActiveTheme as _;
use kg_kit::component::menu::PopupMenuItem;
use kg_kit::component::{h_flex, v_flex};

use super::ended_text;
use crate::design::{Empty, IconButton, SpaceStep, fixed, geometry::review, space};
use crate::kagan::Kagan;
use crate::kagan::actions::{AddProject, NewThread, SaveDiagnostics, StartAgain};
use crate::kagan::controls::{bound_keys, control, dispatch, menu_item};
use crate::terminal::TerminalView;
use crate::theme::{SpaceScale as _, TypeScale as _, terminal_color};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

impl Kagan {
    fn ended_notice(id: &ThreadId, archived: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let line = ended_text(id, cx);
        let recovery = crate::HostClient::global(cx).recovery(id, cx);
        // Offered only where the new-thread screen can run in the folder, by the same test.
        let reusable = Reuse::of(id, cx).is_some();
        let tip = line.clone();
        h_flex()
            .id("ended")
            .w_full()
            .bg(crate::design::terminal_ground(cx))
            .gap_sm(cx)
            .px(px(space(SpaceStep::Lg, cx)))
            .h(px(fixed::BAR_HEIGHT))
            .type_body(cx)
            // The bar sits on the page's ground in both modes, so it reads in the terminal's ink rather than the window's.
            .text_color(terminal_color(Color::Foreground, cx))
            .ui_observe_as(Facts::label("Ended", line.clone()))
            // The exit sentence reads whole beside the steps; the tooltip keeps the whole line for the one that is not.
            .child(
                div()
                    .id("ended-text")
                    .min_w_0()
                    .flex_1()
                    .text_ellipsis()
                    .tooltip(move |window, cx| {
                        kg_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
                    })
                    .child(line)
                    .ui_container(),
            )
            .when(!archived, |row| {
                row.child(
                    crate::design::Button::primary("start-again", "Start again")
                        .on_click(dispatch(StartAgain)),
                )
            })
            .when(reusable, |row| {
                let thread = id.clone();
                row.child(
                    crate::design::Button::secondary("new-thread-here", "New thread here…")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.new_thread_here(&thread, window, cx);
                        })),
                )
            })
            // Saving the diagnostics is the rare step, so it waits behind the bar's own menu and
            // appears only after a failure, where it can help.
            .when(recovery, |row| {
                row.child(control(
                    "ended-more",
                    Facts::button("More actions"),
                    IconButton::new(
                        "ended-more-button",
                        kg_kit::icons::IconName::Ellipsis,
                        "More actions",
                    )
                    .menu(|menu, _, _| {
                        menu.item(
                            PopupMenuItem::element(|_, _| {
                                menu_item("save-diagnostics-ended", "Save diagnostics")
                            })
                            .on_click(|_, window, cx| {
                                window.dispatch_action(Box::new(SaveDiagnostics), cx);
                            }),
                        )
                    }),
                ))
            })
    }

    pub(in crate::kagan) fn render_thread(
        &self,
        view: &Entity<TerminalView>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = view.read(cx).thread().clone();
        let Some(thread) = self.record(&id, cx) else {
            return Self::missing_thread();
        };
        let archived = thread.archived_at.is_some();
        let resting = crate::HostClient::global(cx).resting(&id, cx);
        let live = thread.status.running() || resting;
        // The terminal stays on screen after its program ends, so the last output stays readable.
        let strip = self.render_strip(cx);
        let ended = (!live).then(|| Self::ended_notice(&id, archived, cx));
        v_flex()
            .size_full()
            .children(strip)
            .child(div().flex_1().min_h_0().child(view.clone()))
            .children(ended)
            .into_any_element()
    }

    pub(in crate::kagan) fn render_chat(
        &self,
        view: &Entity<ChatView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = view.read(cx).thread().clone();
        if self.record(&id, cx).is_none() {
            return Self::missing_thread();
        }
        let strip = self.render_strip(cx);
        let body = self.replaced_body(kg_domain::Slot::Chat, window, cx);
        let chat = view.update(cx, |view, cx| view.render_with(body, window, cx));
        v_flex()
            .size_full()
            .children(strip)
            .child(div().flex_1().min_h_0().child(chat))
            .into_any_element()
    }

    pub(in crate::kagan) fn render_welcome(&self, cx: &mut Context<Self>) -> AnyElement {
        let guide = crate::kagan::setup_guide::panel(self, cx);
        let actions = guide.is_none().then(|| {
            h_flex()
                .gap_sm(cx)
                .child(
                    crate::design::Button::primary("new-personal-thread", "New Personal thread")
                        .height(crate::design::Height::Form)
                        .content(
                            h_flex()
                                .items_center()
                                .gap_sm(cx)
                                .child(crate::design::control_label("New Personal thread", cx))
                                .child(welcome_keycap(
                                    "welcome-new-keycap",
                                    &NewThread,
                                    cx.theme().primary_foreground,
                                    cx,
                                )),
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.new_personal_thread(window, cx);
                        })),
                )
                .child(
                    crate::design::Button::quiet("welcome-add-project", "Add project…")
                        .height(crate::design::Height::Form)
                        .content(
                            h_flex()
                                .items_center()
                                .gap_sm(cx)
                                .child(crate::design::control_label("Add project…", cx))
                                .child(welcome_keycap(
                                    "welcome-add-keycap",
                                    &AddProject,
                                    cx.theme().muted_foreground,
                                    cx,
                                )),
                        )
                        .on_click(dispatch(AddProject)),
                )
        });
        v_flex()
            .flex_1()
            .items_center()
            .justify_center()
            .pb(px(review::WELCOME_BOTTOM_LIFT))
            .gap(px(space(SpaceStep::Md, cx)))
            .child(
                div()
                    .id("welcome-mark")
                    .ui_container()
                    .mb(px(space(SpaceStep::Sm, cx)))
                    .child(crate::brand::ringed_mark(
                        cx.theme()
                            .foreground
                            .opacity(crate::theme::fixed::MARK_FADE),
                        crate::design::fixed::WELCOME_MARK,
                    )),
            )
            .child(
                crate::design::display_serif(cx)
                    .id("welcome-title")
                    .ui_container()
                    .child("Run your agent in a thread"),
            )
            .children(actions)
            .child(crate::kagan::commands::welcome_hints(cx))
            .children(guide)
            .into_any_element()
    }

    fn missing_thread() -> AnyElement {
        Empty::new(
            "thread-missing",
            "This thread is gone.",
            "Its folder or thread file was removed.",
            kg_kit::icons::IconName::FileX,
        )
        .page()
        .into_any_element()
    }
}

fn welcome_keycap(
    id: &'static str,
    action: &dyn Action,
    color: gpui::Hsla,
    cx: &App,
) -> impl IntoElement {
    let text = bound_keys(action, cx);
    div()
        .id(id)
        .ui_container()
        .aria_label(SharedString::from(text.clone()))
        .text_color(color)
        .child(text)
}

// The heading keeps whole words up to its budget and ends in an ellipsis. The full title stays in
// the tooltip, and in the heading's name for `kg ui`.
