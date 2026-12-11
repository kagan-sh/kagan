use crate::design::{self, SpaceScale as _, fixed};
use crate::theme::{SpaceStep, TypeScale as _, space};
use gpui_kit::Role;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::input::Input;
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};
use gpui_kit::component::{FocusableExt as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Focusable as _, Half as _, InteractiveElement as _,
    IntoElement, ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    Window, div, px, relative,
};
use kg_core::Workspace;
use kg_domain::{Op, OpResult, ProjectId, ProjectKind, ProjectOp};
use std::path::PathBuf;

use super::{CONTROLS_CONTEXT, LeaveStart, START_CONTEXT, StartThread, project_kind};
use crate::kagan::controls::{bound_strokes, hint, keys_text};
use crate::kagan::{Kagan, StartNextField, StartPreviousField};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

// The fields' width inside the centred form column, as the program row needs it.
pub(in crate::kagan) fn form_width(centre: f32, cx: &App) -> f32 {
    (centre.min(design::geometry::forms::START_COLUMN_WIDTH) - 2. * space(SpaceStep::Xl, cx))
        .max(0.)
}

impl Kagan {
    pub(in crate::kagan) fn render_start(
        &self,
        project: &ProjectId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let name = self
            .sidebar
            .read(cx)
            .project(project)
            .map_or_else(String::new, |project| project.name.clone());
        let kind = project_kind(project, cx);
        let heading = self.start_heading(&name);
        let section = space(SpaceStep::Xl, cx);
        let inset = self.drawer_inset(cx);
        v_flex()
            .id("start-form")
            .size_full()
            .key_context(START_CONTEXT)
            .when_some(self.start.form_focus.clone(), |form, focus| {
                form.track_focus(&focus).tab_stop(false)
            })
            .on_action(cx.listener(|this, _: &LeaveStart, window, cx| {
                this.escape_start(window, cx);
            }))
            .on_action(cx.listener(|this, _: &StartThread, window, cx| {
                this.start_thread(window, cx);
            }))
            .on_action(cx.listener(|this, _: &StartNextField, window, cx| {
                this.start_next_field(window, cx);
            }))
            .on_action(cx.listener(|this, _: &StartPreviousField, window, cx| {
                this.start_previous_field(window, cx);
            }))
            .child(
                v_flex()
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .items_center()
                    .when(inset > 0., |page| page.pr(px(inset)))
                    .child(
                        v_flex()
                            .w_full()
                            .max_w(px(design::geometry::forms::START_COLUMN_WIDTH))
                            .h_full()
                            .min_h_0()
                            .px(px(section))
                            .key_context(CONTROLS_CONTEXT)
                            .child(
                                div()
                                    .relative()
                                    .w_full()
                                    .flex_1()
                                    .min_h_0()
                                    .child(
                                        // The mark, the heading and the form's few fields scroll as
                                        // one page, and the actions sit at the column's foot.
                                        v_flex()
                                            .id("start-fields")
                                            .ui_container()
                                            .size_full()
                                            .min_h_0()
                                            .overflow_y_scroll()
                                            .track_scroll(&self.start.scroll)
                                            .child(
                                                self.start_fields(
                                                    &name, &heading, kind, window, cx,
                                                ),
                                            ),
                                    )
                                    .child(
                                        // In the column's 24-point padding, so no field's text
                                        // passes under the bar.
                                        div()
                                            .id("start-fields-bar")
                                            .ui_container()
                                            .absolute()
                                            .top_0()
                                            .bottom_0()
                                            .right(-Scrollbar::width())
                                            .w(Scrollbar::width())
                                            .child(
                                                Scrollbar::vertical(&self.start.scroll)
                                                    .id("start-fields-bar-scroll")
                                                    .mode(ScrollbarMode::Scrolling)
                                                    .viewport_from_layout(),
                                            ),
                                    ),
                            ),
                    ),
            )
            .into_any_element()
    }

    // The welcome's moment at the top of the page: the ringed kg mark, then the one serif line
    // that names the screen, with the project in muted after it.
    fn start_head(&self, name: &str, heading: &str, cx: &App) -> AnyElement {
        v_flex()
            .id("start-head")
            .ui_container()
            .w_full()
            .items_center()
            .gap(px(space(SpaceStep::Md, cx)))
            .child(
                div()
                    .id("start-mark")
                    .ui_container()
                    .child(crate::brand::ringed_mark(
                        cx.theme().foreground.opacity(fixed::MARK_FADE),
                        fixed::FORM_MARK,
                    )),
            )
            .child(self.start_title(name, heading, cx))
            .into_any_element()
    }

    // The thread's own name alone, under the heading: a quiet field, named by its placeholder.
    fn title_field(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(title) = self.start.title.as_ref() else {
            return div().into_any_element();
        };
        let focused = title.focus_handle(cx).is_focused(window);
        crate::design::Field::new("start-title")
            .facts(Facts::input("Thread title", title, cx))
            .focused(focused)
            .render(
                Input::new(title)
                    .bordered(false)
                    .focus_ring(false)
                    .type_body(cx)
                    .min_h(px(fixed::FORM_CONTROL_HEIGHT))
                    .small(),
                cx,
            )
    }

    // The form's fields, top to bottom: the title, the plugin ask when there is one, the program
    // seals, the sentence the rest folds into, and the actions at the column's foot.
    fn start_fields(
        &self,
        name: &str,
        heading: &str,
        kind: Option<ProjectKind>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let section = space(SpaceStep::Xl, cx);
        let top = space(
            if self.start.has_ask() {
                SpaceStep::Md
            } else {
                SpaceStep::Xl
            },
            cx,
        );
        v_flex()
            .flex_shrink_0()
            .w_full()
            .my_auto()
            .gap(px(section))
            .pt(px(top))
            .pb(px(section))
            .child(self.start_head(name, heading, cx))
            .children((!self.start.has_ask()).then(|| self.title_field(window, cx)))
            .children(
                self.start
                    .ask
                    .as_ref()
                    .map(|ask| self.plugin_ask(ask, window, cx)),
            )
            .child(self.picker.clone())
            .child(self.start_sentence_row(kind, window, cx))
            .children(self.folder_note(kind, cx))
            .children(self.start_fold(kind, window, cx))
            .children(self.setup_block(cx))
            .children(
                (self.start.prompt.is_some() && self.start.ask.is_none()).then(|| {
                    div()
                        .id("start-fork-note")
                        .type_caption(cx)
                        .text_color(cx.theme().muted_foreground)
                        .ui_observe_as(Facts {
                            role: Role::Status,
                            ..Facts::button("Fork prompt")
                        })
                        .child("The skill's fork prompt is typed into the program after Start.")
                }),
            )
            .child(self.start_actions(kind, window, cx))
            .into_any_element()
    }

    // "New thread" in the serif, then the project in muted: the project is the context, not the
    // action. A long project keeps the line inside the column and cuts itself.
    fn start_title(&self, name: &str, heading: &str, cx: &App) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let heading: SharedString = heading.to_owned().into();
        let title = self.start.ask_title.as_deref().unwrap_or("New thread");
        let named = self.start.reuse.is_none();
        let head = if named {
            crate::design::display_serif(cx)
                .flex_shrink_0()
                .child(title.to_owned())
                .into_any_element()
        } else {
            crate::design::display_serif(cx)
                .max_w_full()
                .min_w_0()
                .text_ellipsis()
                .child(heading.to_string())
                .into_any_element()
        };
        let line = div()
            .id("start-prompt")
            .ui_container()
            .aria_label(heading.clone())
            .flex()
            .w_full()
            .min_w_0()
            .items_baseline()
            .justify_center()
            .gap(px(space(SpaceStep::Xs, cx)))
            .child(head);
        if named {
            line.child(
                crate::design::display_serif(cx)
                    .min_w_0()
                    .text_ellipsis()
                    .text_color(muted)
                    .child(format!("in {name}")),
            )
            .into_any_element()
        } else {
            line.into_any_element()
        }
    }

    // Cancel leaves the screen the way Escape does. Start is the default commit, so it keeps its key.
    fn start_actions(
        &self,
        kind: Option<ProjectKind>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let ready = self.start_ready(kind, cx);
        let retry = self.setup_retry_pending();
        let label = match (retry, self.start.ask.is_some()) {
            (true, _) => "Retry setup",
            (false, true) => "Build plugin",
            (false, false) => "Start",
        };
        // Start waits for the branch's setup script, so say so while it is missing. On the ask,
        // the free line says where Build plugin will leave the first message. A program that
        // cannot start is said beside the disabled button, where the person is looking.
        let reason: Option<SharedString> = if retry {
            Some("Fix .kagan/setup, then retry.".into())
        } else if kind.is_some() && !self.setup_ready() {
            Some("Start is off until kagan reads this branch’s setup script.".into())
        } else if let Err(why) = self.picker.read(cx).command(cx) {
            Some(why.into())
        } else {
            self.ask_hint(cx).map(SharedString::from)
        };
        let no_reason = reason.is_none();
        h_flex()
            .id("start-actions")
            .ui_container()
            .key_context(CONTROLS_CONTEXT)
            .w_full()
            .items_center()
            .gap_sm(cx)
            .children(reason.map(|text| {
                div()
                    .flex_1()
                    .min_w_0()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(hint("start-reason", text, muted, cx))
            }))
            .children(no_reason.then(|| div().flex_1()))
            .child(cancel_control(window, cx))
            .child(Self::start_control(label, ready, window, cx))
            .into_any_element()
    }

    fn start_control(
        label: &'static str,
        ready: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let keys = bound_strokes(&StartThread, cx);
        let key_label = keys_text(&keys);
        let enter = matches!(keys.as_slice(), [key] if key.key == "enter");
        let focus = crate::kagan::tab_stop(window, cx, "start-focus");
        let ring_color = cx.theme().ring;
        h_flex()
            .id("start")
            .occlude()
            .ui_report_as(Facts {
                focus: Some(focus.clone()),
                disabled: !ready,
                ..Facts::button(label)
            })
            .h(px(fixed::FORM_CONTROL_HEIGHT))
            .px(px(space(SpaceStep::Lg, cx)))
            .items_center()
            .gap(px(fixed::GAP_ICON))
            .rounded(cx.theme().radius)
            .bg(if ready {
                cx.theme().primary
            } else {
                cx.theme().muted
            })
            .text_color(if ready {
                cx.theme().primary_foreground
            } else {
                cx.theme().muted_foreground
            })
            .track_focus(&focus)
            .tab_stop(ready)
            .in_focus(move |ring| {
                ring.border(px(design::FOCUS_WIDTH))
                    .border_color(ring_color)
            })
            .child(div().type_body(cx).child(label))
            .child(
                div()
                    .id("start-key")
                    .ui_container()
                    .aria_label(key_label)
                    .flex()
                    .items_center()
                    .child(if enter {
                        Icon::new(gpui_kit::assets::IconName::CornerDownLeft)
                            .with_size(px(fixed::KIND_COLUMN))
                            .into_any_element()
                    } else {
                        h_flex()
                            .gap(px(space(SpaceStep::Xs, cx)))
                            .children(keys.into_iter().map(Kbd::new))
                            .into_any_element()
                    }),
            )
            .when(ready, |button| {
                button
                    .on_key_down(
                        cx.listener(|this, event: &gpui_kit::KeyDownEvent, window, cx| {
                            if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                                cx.stop_propagation();
                                this.start_thread(window, cx);
                            }
                        }),
                    )
                    .on_click(cx.listener(|this, _, window, cx| this.start_thread(window, cx)))
            })
            .into_any_element()
    }

    pub(crate) fn add_picked_project(path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let added = Workspace::dispatch(Op::Project(ProjectOp::Add { path }), cx);
        let window = window.window_handle();
        cx.spawn(async move |this, cx| match added.await {
            Ok(OpResult::Project(project)) => {
                _ = cx.update_window(window, |_, window, cx| {
                    _ = this.update(cx, |this, cx| this.show_start(project.id, window, cx));
                });
            }
            Ok(_) => {}
            Err(error) => {
                _ = this.update(cx, |this, cx| {
                    this.note = Some(format!("Could not add the project: {error}").into());
                    cx.notify();
                });
            }
        })
        .detach();
    }
}

fn cancel_control(window: &mut Window, cx: &mut Context<Kagan>) -> AnyElement {
    let cancel_key = bound_strokes(&LeaveStart, cx).into_iter().next();
    let focus = crate::kagan::tab_stop(window, cx, "start-cancel-focus");
    let hover = cx.theme().list_hover;
    let ring_color = cx.theme().ring;
    h_flex()
        .id("start-cancel")
        .occlude()
        .ui_report_as(Facts {
            focus: Some(focus.clone()),
            ..Facts::button("Cancel")
        })
        .h(px(fixed::FORM_CONTROL_HEIGHT))
        .px(px(space(SpaceStep::Md, cx)))
        .items_center()
        .gap(px(fixed::GAP_ICON))
        .rounded(cx.theme().radius)
        .hover(move |button| button.bg(hover))
        .track_focus(&focus)
        .tab_stop(true)
        .in_focus(move |ring| {
            ring.border(px(design::FOCUS_WIDTH))
                .border_color(ring_color)
        })
        .child(div().type_body(cx).child("Cancel"))
        .children(cancel_key.map(|_| {
            // The word, not the platform's escape glyph, in the cap `Kbd` draws.
            div()
                .id("cancel-key")
                .ui_container()
                .aria_label("esc")
                .py(px(fixed::GAP_TIGHT))
                .px(px(space(SpaceStep::Xs, cx)))
                .min_w(px(fixed::PILL))
                .text_center()
                .rounded(cx.theme().radius.half())
                .line_height(relative(1.))
                .text_xs()
                .whitespace_normal()
                .flex_shrink_0()
                .text_color(cx.theme().muted_foreground)
                .bg(cx.theme().tokens.muted)
                .child("esc")
        }))
        .on_key_down(
            cx.listener(|this, event: &gpui_kit::KeyDownEvent, window, cx| {
                if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                    cx.stop_propagation();
                    this.leave_start(window, cx);
                }
            }),
        )
        .on_click(cx.listener(|this, _, window, cx| this.leave_start(window, cx)))
        .into_any_element()
}
