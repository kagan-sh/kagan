use crate::theme::{SpaceStep, TypeScale as _, space};
use gpui_kit::Role;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};
use gpui_kit::component::{Disableable as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Action, AnyElement, App, AppContext as _, Context, Half as _, Hsla, InteractiveElement as _,
    IntoElement, ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    Window, div, px, relative,
};
use kg_core::Workspace;
use kg_domain::{Op, OpResult, ProjectId, ProjectKind, ProjectOp};
use std::path::PathBuf;

use super::{CONTROLS_CONTEXT, LeaveStart, START_CONTEXT, StartThread, project_kind};
use crate::kagan::controls::{
    CONTROL_HEIGHT, SEGMENT_WIDTH, Selected, bound_strokes, control, hint, keys_text, reported,
};
use crate::kagan::{Kagan, UseChatLink, UseTerminalLink};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

// The form is one centred column this wide, however wide the center is.
pub(in crate::kagan) const COLUMN_WIDTH: f32 = 760.;
const KEY_GAP: f32 = 6.;
// The fields' width inside the centred form column, as the program grid needs it.
pub(in crate::kagan) fn form_width(centre: f32, cx: &App) -> f32 {
    (centre.min(COLUMN_WIDTH) - 2. * space(SpaceStep::Xl, cx)).max(0.)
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
        let ready = self.start_ready(kind, cx);
        let section = space(SpaceStep::Xl, cx);
        // The fields scroll inside the centre, and the actions sit in a fixed bar under them.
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
            .child(
                v_flex()
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .items_center()
                    .child(
                        v_flex()
                            .w_full()
                            .max_w(px(COLUMN_WIDTH))
                            .h_full()
                            .min_h_0()
                            .pt(px(section))
                            .px(px(section))
                            .key_context(CONTROLS_CONTEXT)
                            .child(
                                div()
                                    .relative()
                                    .w_full()
                                    .flex_1()
                                    .min_h_0()
                                    .child(
                                        v_flex()
                                            .id("start-fields")
                                            .ui_container()
                                            .size_full()
                                            .min_h_0()
                                            .overflow_y_scroll()
                                            .track_scroll(&self.start.scroll)
                                            .child(
                                                v_flex()
                                                    .flex_shrink_0()
                                                    .gap(px(section))
                                                    .pb(px(section))
                                                    .child(self.start_title(&name, &heading, cx))
                                                    .child(self.title_field(cx))
                                                    .child(self.picker.clone())
                                                    .children(self.run_as(window, cx))
                                                    .children(
                                                        kind.map(|kind| {
                                                            self.render_folder(kind, window, cx)
                                                        }),
                                                    )
                                                    .children(self.start.prompt.is_some().then(|| {
                                                        div()
                                                            .id("start-fork-note")
                                                            .type_caption(cx)
                                                            .text_color(cx.theme().muted_foreground)
                                                            .ui_observe_as(Facts {
                                                                role: Role::Status,
                                                                ..Facts::button("Fork prompt")
                                                            })
                                                            .child("The skill's fork prompt is typed into the program after Start.")
                                                    }))
                                                    .children(self.setup_block(cx)),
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
                                                    .mode(ScrollbarMode::Always)
                                                    .viewport_from_layout(),
                                            ),
                                    ),
                            ),
                    ),
            )
            .child(self.start_actions(kind, ready, window, cx))
            .into_any_element()
    }

    // The thread's own name, first, so a keyboard user names the thread before choosing a program.
    fn title_field(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(title) = self.start.title.as_ref() else {
            return div().into_any_element();
        };
        let muted = cx.theme().muted_foreground;
        v_flex()
            .gap_2()
            .child(
                div()
                    .id("title-caption")
                    .ui_container()
                    .type_small(cx)
                    .text_color(muted)
                    .aria_label("Title")
                    .child("Title"),
            )
            .child(
                control(
                    "start-title",
                    Facts::input("Thread title", title, cx),
                    Input::new(title)
                        .text_size(gpui_kit::px(crate::theme::type_body(cx)))
                        .min_h(px(CONTROL_HEIGHT))
                        .small(),
                )
                .flex()
                .h(px(CONTROL_HEIGHT)),
            )
            .into_any_element()
    }

    // "New thread" in ink, then the project in muted: the project is the context, not the action.
    fn start_title(&self, name: &str, heading: &str, cx: &App) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let heading: SharedString = heading.to_owned().into();
        let project = self.start.reuse.is_none().then(|| format!("in {name}"));
        div()
            .id("start-prompt")
            .ui_container()
            .aria_label(heading.clone())
            .flex()
            .items_center()
            .gap(px(space(SpaceStep::Xs, cx)))
            .child(
                div()
                    .type_title(cx)
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .child(if project.is_some() {
                        "New thread".into()
                    } else {
                        heading.clone()
                    }),
            )
            .children(project.map(|project| div().type_title(cx).text_color(muted).child(project)))
            .into_any_element()
    }

    // Run as: Terminal or Chat, for an agent that answers ACP. Anything else only has a terminal.
    fn run_as(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let program = self.picker.read(cx).command(cx).ok()?;
        kg_domain::acp_command(&program)?;
        let chat = self.start.link(&program) == kg_domain::Link::Acp;
        let starting = self.start.starting;
        let focus = self.start.segments_focus.clone();
        let focused = window.last_input_was_keyboard()
            && focus
                .as_ref()
                .is_some_and(|focus| focus.contains_focused(window, cx));
        let toggle =
            |id: &'static str, name: SharedString, selected: bool, action: Box<dyn Action>| {
                let mark = if selected {
                    Selected::Yes
                } else {
                    Selected::No
                };
                crate::kagan::controls::segment(format!("{id}-segment"), mark, cx)
                    .type_body(cx)
                    .h_full()
                    .min_w(px(SEGMENT_WIDTH))
                    .flex_1()
                    .disabled(starting)
                    .child(control(
                        id,
                        Facts {
                            role: Role::RadioButton,
                            disabled: starting,
                            selected: Some(selected),
                            ..Facts::button(name.clone())
                        },
                        name,
                    ))
                    .on_click(move |_, window, cx| window.dispatch_action(action.boxed_clone(), cx))
            };
        let row = crate::kagan::controls::segments(cx)
            .id("run-as-segments")
            .w_full()
            .h(px(CONTROL_HEIGHT))
            .when_some(focus.clone(), |row, focus| {
                row.track_focus(&focus).tab_stop(false)
            })
            .when(focused, |row| row.border_color(cx.theme().ring))
            .child(toggle(
                "run-as-terminal",
                "Terminal".into(),
                !chat,
                Box::new(UseTerminalLink),
            ))
            .child(toggle(
                "run-as-chat",
                "Chat".into(),
                chat,
                Box::new(UseChatLink),
            ));
        // The two segments are the Tab stops; the row reports their focus as one named group.
        let row = match focus {
            Some(focus) => row
                .ui_report_as(Facts {
                    role: Role::RadioGroup,
                    focus: Some(focus),
                    ..Facts::button("Run as")
                })
                .into_any_element(),
            None => row.into_any_element(),
        };
        Some(
            v_flex()
                .gap_2()
                .child(
                    div()
                        .id("run-as-caption")
                        .ui_container()
                        .type_small(cx)
                        .text_color(cx.theme().muted_foreground)
                        .aria_label("Run as")
                        .child("Run as"),
                )
                .child(row)
                .children(chat.then(|| {
                    div()
                        .id("run-as-chat-note")
                        .type_caption(cx)
                        .text_color(cx.theme().muted_foreground)
                        .child("This agent answers in the thread’s transcript. You type prompts here; there is no terminal.")
                }))
                .into_any_element(),
        )
    }

    // Cancel leaves the screen the way Escape does. Start is the default commit, so it keeps its key.
    fn start_actions(
        &self,
        kind: Option<ProjectKind>,
        ready: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let retry = self.setup_retry_pending();
        let label = if retry { "Retry setup" } else { "Start" };
        // Start waits for the branch's setup script, so say so while it is missing.
        let reason = if retry {
            Some("Fix .kagan/setup, then retry.")
        } else {
            (kind.is_some() && !self.setup_ready())
                .then_some("Start is off until kagan reads this branch’s setup script.")
        };
        footer(
            reason,
            cancel_control(window, cx),
            self.start_control(label, ready, window, cx),
            muted,
            cx,
        )
    }

    fn start_control(
        &self,
        label: &'static str,
        ready: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let keys = bound_strokes(&StartThread, cx);
        let key_label = keys_text(&keys);
        let enter = matches!(keys.as_slice(), [key] if key.key == "enter");
        let focus = crate::kagan::tab_stop(window, cx, "start-focus");
        reported(
            "start",
            Facts {
                focus: Some(focus.clone()),
                disabled: !ready,
                ..Facts::button(label)
            },
            Button::new("start-button-control")
                .primary()
                .h(px(CONTROL_HEIGHT))
                .px(px(space(SpaceStep::Lg, cx)))
                .loading(self.start.starting)
                .disabled(!ready)
                .track_focus(&focus)
                .child(
                    h_flex()
                        .gap(px(KEY_GAP))
                        .items_center()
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
                                        .with_size(px(12.))
                                        .into_any_element()
                                } else {
                                    h_flex()
                                        .gap_1()
                                        .children(keys.into_iter().map(Kbd::new))
                                        .into_any_element()
                                }),
                        ),
                )
                .on_click(cx.listener(|this, _, window, cx| this.start(window, cx))),
        )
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

fn footer(
    reason: Option<&'static str>,
    cancel: AnyElement,
    start: AnyElement,
    muted: Hsla,
    cx: &App,
) -> AnyElement {
    div()
        .id("start-footer")
        .ui_container()
        .flex_shrink_0()
        .relative()
        .w_full()
        .key_context(CONTROLS_CONTEXT)
        .border_t_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().background)
        // The fields pass under this bar, so their cut edge fades instead of ending hard.
        .child(
            div()
                .id("start-footer-fade")
                .ui_container()
                .absolute()
                .left_0()
                .right_0()
                .top(px(-16.))
                .h(px(16.))
                .bg(gpui_kit::linear_gradient(
                    0.,
                    gpui_kit::linear_color_stop(cx.theme().background, 0.),
                    gpui_kit::linear_color_stop(cx.theme().background.opacity(0.), 1.),
                )),
        )
        .child(
            v_flex()
                .w_full()
                .max_w(px(COLUMN_WIDTH))
                .mx_auto()
                .px(px(space(SpaceStep::Xl, cx)))
                .py(px(space(SpaceStep::Md, cx)))
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .gap_2()
                        .children(reason.map(|text| {
                            div()
                                .flex_1()
                                .min_w_0()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(hint("start-reason", text, muted, cx))
                        }))
                        .children(reason.is_none().then(|| div().flex_1()))
                        .child(cancel)
                        .child(start),
                ),
        )
        .into_any_element()
}

fn cancel_control(window: &mut Window, cx: &mut Context<Kagan>) -> AnyElement {
    let cancel_key = bound_strokes(&LeaveStart, cx).into_iter().next();
    let focus = crate::kagan::tab_stop(window, cx, "start-cancel-focus");
    reported(
        "start-cancel",
        Facts {
            focus: Some(focus.clone()),
            ..Facts::button("Cancel")
        },
        Button::new("start-cancel-button")
            .ghost()
            .h(px(CONTROL_HEIGHT))
            .px(px(space(SpaceStep::Md, cx)))
            .track_focus(&focus)
            .child(
                h_flex()
                    .gap(px(KEY_GAP))
                    .items_center()
                    .child(div().type_body(cx).child("Cancel"))
                    .children(cancel_key.map(|_| {
                        // The word, not the platform's escape glyph, in the cap `Kbd` draws.
                        div()
                            .id("cancel-key")
                            .ui_container()
                            .aria_label("esc")
                            .py_0p5()
                            .px_1()
                            .min_w_5()
                            .text_center()
                            .rounded(cx.theme().radius.half())
                            .line_height(relative(1.))
                            .text_xs()
                            .whitespace_normal()
                            .flex_shrink_0()
                            .text_color(cx.theme().muted_foreground)
                            .bg(cx.theme().tokens.muted)
                            .child("esc")
                    })),
            )
            .on_click(cx.listener(|this, _, window, cx| this.leave_start(window, cx))),
    )
    .into_any_element()
}
