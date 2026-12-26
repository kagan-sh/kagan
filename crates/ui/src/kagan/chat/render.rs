use crate::kagan::chat::view::{ChatView, Place};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, Bounds, Context, Focusable as _, InteractiveElement as _, IntoElement,
    MouseButton, ParentElement as _, Pixels, Render, SharedString, StyleRefinement, Styled as _,
    Window, div, px,
};
use kg_kit::component::ActiveTheme as _;
use kg_kit::component::message_scroller::{MessageScroller, MessageScrollerState};
use kg_kit::component::scroll::Scrollbar;
use kg_kit::component::v_flex;

use super::{CONTEXT, composer, meridian, work};
use crate::design::geometry::chat::TRANSCRIPT_ROW_INSET;
use crate::design::{IconButton, SpaceStep, fixed, space};
use crate::kagan::actions::{CancelTurn, ContinueInNewThread, EditMessage, SendChat};
use crate::kagan::attention;
use crate::kagan::controls::reported;
use crate::theme::TypeScale as _;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

impl Render for ChatView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.render_with(None, window, cx)
    }
}

impl ChatView {
    pub(crate) fn render_with(
        &mut self,
        transcript: Option<AnyElement>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.frame.focus_prompt {
            cx.defer_in(window, |this, window, cx| {
                this.frame.focus_prompt = false;
                let focus = this.prompt.read(cx).focus_handle(cx);
                window.focus(&focus, cx);
            });
        }
        let answering = self.answering(cx);
        let running = self.running(cx);
        let body = match transcript {
            Some(transcript) => transcript,
            None => self.transcript(window, cx).into_any_element(),
        };
        let below = composer::bottom(self, answering, running, window, cx);
        // An embed names its thread: two panels can show the same agent's two transcripts.
        let title = (self.place == Place::Embedded).then(|| {
            crate::HostClient::global(cx)
                .thread(&self.thread, cx)
                .map_or_else(|| self.thread.0.clone(), |thread| thread.title)
        });
        v_flex()
            .size_full()
            .min_h_0()
            .key_context(CONTEXT)
            .on_action(cx.listener(|this, _: &CancelTurn, window, cx| this.cancel_turn(window, cx)))
            .on_action(cx.listener(|this, _: &SendChat, window, cx| this.steer_draft(window, cx)))
            .on_action(
                cx.listener(|this, _: &EditMessage, window, cx| this.edit_message(window, cx)),
            )
            .on_action(cx.listener(|this, _: &ContinueInNewThread, window, cx| {
                this.continue_thread(window, cx);
            }))
            .when_some(title, |root, title| {
                root.child(
                    div()
                        .id("chat-embedded-thread")
                        .ui_observe_as(Facts::label("Thread", title.clone()))
                        .flex_none()
                        .px(px(space(SpaceStep::Lg, cx)))
                        .pt(px(space(SpaceStep::Sm, cx)))
                        .type_caption(cx)
                        .text_color(cx.theme().muted_foreground)
                        .child(title),
                )
            })
            .child(body)
            .child(below)
            .into_any_element()
    }
}

impl ChatView {
    // The question this thread waits on, as the one quiet line the transcript keeps for it.
    pub(super) fn awaiting(&self, cx: &App) -> Option<SharedString> {
        let attention = attention::global(cx);
        let asked = attention
            .read(cx)
            .questions
            .iter()
            .find(|asked| asked.thread_id == self.thread && !asked.is_permission())?;
        Some(format!("Waiting for answer {}", asked.title).into())
    }

    fn transcript(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let weak = cx.weak_entity();
        let scroller = self.scroller.clone();
        let empty = self.transcript.rows.is_empty();
        let empty_text = composer::empty_text(self, cx);
        let meridian = meridian::render(self, &weak, window, cx);
        // The row the top cuts, so its edge dissolves like the bottom's, and whether the reader is
        // away from the live end, which is the one time the way back is drawn.
        let top = scroller.read(cx).logical_scroll_top();
        let cut = top.item_ix > 0 || top.offset_in_item > px(0.);
        let away = scroller.read(cx).is_scrolled_up();
        // One rhythm for the whole transcript: 8 px at its ends, then 8 px under every top-level
        // row, so a turn, its answer and the next turn read as three blocks. The scroller fills the
        // panel and every row carries the 16 px inset, so the bar sits at the panel's edge and the
        // words stay in the one column the box uses.
        let list = MessageScroller::new("chat-rows", scroller.clone(), move |index, window, cx| {
            row_at(&weak, index, window, cx)
        })
        .with_row_style(
            StyleRefinement::default()
                .px(px(TRANSCRIPT_ROW_INSET))
                .pb(px(0.)),
        )
        .with_list_style(
            StyleRefinement::default()
                .pt(px(space(SpaceStep::Sm, cx)))
                .pb(px(space(SpaceStep::Sm, cx))),
        )
        .with_bottom_fade(cx.theme().background)
        // The way back to the live end is kagan's own control, so it is in the accessibility tree
        // and on the Tab path; the kit's is drawn outside both.
        .jump_button(false);
        v_flex()
            .id("chat-transcript")
            .ui_container()
            .relative()
            .flex_1()
            .min_h_0()
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.copied_release(window, cx)),
            )
            // A release past the transcript's edge lands on a control that may swallow the
            // bubble, so the capture phase ends the selection here.
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.copied_release(window, cx)),
            )
            // Opt+Up and Opt+Down step between the person's messages while they read. The chord
            // is not bound anywhere else; in a text field the field keeps it.
            .capture_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                if !event.keystroke.modifiers.alt {
                    return;
                }
                let forward = match event.keystroke.key.as_str() {
                    "down" => true,
                    "up" => false,
                    _ => return,
                };
                this.meridian_step_prompt(forward, cx);
                cx.stop_propagation();
            }))
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .gap(px(space(SpaceStep::Xs, cx)))
                    .when(empty, |column| {
                        column
                            .max_w(px(composer::COLUMN))
                            .mx_auto()
                            .w_full()
                            .px(px(space(SpaceStep::Lg, cx)))
                            .items_center()
                            .justify_center()
                            .child(nothing_yet(empty_text.clone().into(), cx))
                    })
                    .when(!empty, |column| {
                        // A row cuts its title to the width it had at the last paint, so the list
                        // tells the view how wide it is.
                        let measured = cx.weak_entity();
                        column.child(
                            div()
                                .flex_1()
                                .min_h_0()
                                .on_children_prepainted(
                                    move |bounds: Vec<Bounds<Pixels>>, _, cx| {
                                        let width = bounds.first().map(|b| {
                                            b.size.width.as_f32() - 2. * TRANSCRIPT_ROW_INSET
                                        });
                                        let height = bounds.first().map(|b| b.size.height.as_f32());
                                        _ = measured.update(cx, |this, cx| {
                                            if this.row_width != width
                                                || this.track_height != height
                                            {
                                                this.row_width = width;
                                                this.track_height = height;
                                                // A size fixed during paint is the next frame's:
                                                // ask for that frame, once.
                                                let view = cx.entity_id();
                                                cx.defer(move |cx| cx.notify(view));
                                            }
                                        });
                                    },
                                )
                                .child(list),
                        )
                    }),
            )
            // The meridian is drawn after the top fade, and the fade ends before the scroll bar's
            // lane, so neither the top tick nor the bar's head is painted over.
            .when(cut, |root| root.child(top_fade(cx)))
            .children(meridian)
            .when(away, |root| {
                root.child(jump_to_latest(scroller.clone(), window, cx))
            })
    }

    pub(super) fn compact(tokens: u64) -> String {
        if tokens >= 1_000_000 {
            format!("{}M", tokens / 1_000_000)
        } else if tokens >= 1_000 {
            format!("{}K", tokens / 1_000)
        } else {
            tokens.to_string()
        }
    }
}

// The one word a copy says, wherever its words came from and wherever they were shown.

fn nothing_yet(text: SharedString, cx: &App) -> AnyElement {
    div()
        .id("chat-empty")
        .ui_observe_as(Facts::label(text.clone(), text.clone()))
        .type_body(cx)
        .text_color(cx.theme().muted_foreground)
        .child(text)
        .into_any_element()
}

// The row the top cuts ends on its bubble's border, which reads as a bar under the header: the
// same fade the bottom keeps dissolves it, while the reader is away from the transcript's top. It
// stops where the kit's bar lane begins, so a scrolled bar's head keeps its colour.
fn top_fade(cx: &App) -> AnyElement {
    let ground = cx.theme().background;
    div()
        .id("chat-top-fade")
        .ui_container()
        .absolute()
        .left_0()
        .right(Scrollbar::width())
        .top_0()
        .h(px(space(SpaceStep::Xl, cx)))
        .bg(gpui::linear_gradient(
            180.,
            gpui::linear_color_stop(ground, 0.),
            gpui::linear_color_stop(ground.opacity(0.), 1.),
        ))
        .into_any_element()
}

// The one way back to the live end: a circle over the transcript's foot that takes the keyboard
// and says its name, so a pointer, a key and a screen reader all reach it.
fn jump_to_latest(
    scroller: gpui::Entity<MessageScrollerState>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let focus = crate::design::tab_stop(window, cx, "chat-jump-focus");
    div()
        .absolute()
        .left_0()
        .right_0()
        .bottom(px(space(SpaceStep::Sm, cx)))
        .flex()
        .justify_center()
        .child(reported(
            "chat-jump",
            Facts {
                focus: Some(focus.clone()),
                ..Facts::button("Jump to latest")
            },
            IconButton::secondary(
                "chat-jump-button",
                kg_kit::icons::IconName::ArrowDown,
                "Jump to latest",
            )
            .focus(&focus)
            .on_click(move |_, _, cx| {
                scroller.update(cx, MessageScrollerState::scroll_to_end);
            }),
        ))
        .into_any_element()
}

fn row_at(
    weak: &gpui::WeakEntity<ChatView>,
    index: usize,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    // The list's own 8 px closes the transcript, so the last row carries no gap of its own.
    let (row, rows, working, waiting) = weak
        .read_with(cx, |this, cx| {
            (
                this.transcript.rows.get(index).cloned(),
                this.transcript.rows.len(),
                this.working,
                this.awaiting(cx),
            )
        })
        .unwrap_or((None, 0, false, None));
    let tail = index + 1 == rows + usize::from(working) + usize::from(waiting.is_some());
    let gap = if tail { 0. } else { space(SpaceStep::Sm, cx) };
    let Some(row) = row else {
        let child = if index == rows && working {
            working_row(cx)
        } else {
            waiting.map_or_else(
                || div().into_any_element(),
                |waiting| {
                    div()
                        .id("chat-waiting")
                        .ui_observe_as(Facts::label(waiting.clone(), waiting.clone()))
                        .type_caption(cx)
                        .text_color(cx.theme().muted_foreground)
                        .child(waiting)
                        .into_any_element()
                },
            )
        };
        return column().pb(px(gap)).child(child).into_any_element();
    };
    let open = weak
        .read_with(cx, |this, cx| this.is_open(index, cx))
        .unwrap_or(false);
    let live = weak
        .read_with(cx, |this, cx| {
            this.busy(cx) && index + 1 == this.transcript.rows.len()
        })
        .unwrap_or(false);
    column()
        .pb(px(gap))
        .child(work::row_element(&row, open, live, 0., weak, window, cx))
        .into_any_element()
}

// The one column the transcript and the prompt box share: the scroller fills the panel, so every
// row brings the column back to COLUMN wide and centres it.
fn column() -> gpui::Div {
    div().max_w(px(composer::COLUMN)).mx_auto().w_full()
}

fn working_row(cx: &mut App) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    div()
        .id("chat-working")
        .ui_observe_as(Facts::label("Working", "working"))
        .h(px(crate::theme::row_height(cx)))
        .flex()
        .items_center()
        .gap(px(fixed::GAP_ICON))
        .text_color(muted)
        .type_caption(cx)
        .child(crate::theme::Tone::Busy.mark(cx))
        .child("Working…")
        .into_any_element()
}
