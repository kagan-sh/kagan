use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::input::{Paste, Textarea};
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Bounds, Context, ElementId, FocusHandle, Focusable as _,
    InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Role, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use kg_core::Workspace;
use kg_domain::{Op, PendingInteraction, ThreadOp, ThreadStatus};
use std::path::PathBuf;

use super::ChatView;
use super::card;
use super::embed;
pub(super) use crate::design::geometry::composer::COLUMN;
use crate::design::{self, SpaceStep, alpha, geometry::composer as geo, note::ComposerNote, space};
use crate::kagan::SaveDiagnostics;
use crate::kagan::controls::{control, dispatch, menu_item, reported};
use crate::theme::{SpaceScale as _, TypeScale as _};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

// Permanent 1pt transparent border keeps keyboard focus from shifting layout by 1pt.
pub(super) fn interactive_chip(
    id: impl Into<ElementId>,
    focus: &FocusHandle,
    cx: &App,
) -> Stateful<gpui_kit::Div> {
    let ring = cx.theme().ring;
    h_flex()
        .id(id)
        .cursor_pointer()
        .items_center()
        .border_1()
        .border_color(gpui_kit::transparent_black())
        .focus_visible(move |chip| chip.border_color(ring))
        .track_focus(focus)
}

impl ChatView {
    fn stop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let op = Op::Thread(ThreadOp::Stop {
            id: self.thread.clone(),
        });
        self.run(op, window, cx, |this, result, _window, _cx| {
            if let Err(error) = result {
                this.notice = Some(ComposerNote::failed(format!(
                    "Could not stop the thread: {error}"
                )));
            }
        });
    }

    pub(super) fn choose(&mut self, option: String, value: String, cx: &mut Context<Self>) {
        let (name, picked) = self
            .transcript
            .options
            .iter()
            .find(|known| known.id == option)
            .map_or_else(
                || (option.clone(), value.clone()),
                |known| {
                    let picked = known
                        .values
                        .iter()
                        .find(|offered| offered.value == value)
                        .map_or_else(|| value.clone(), |offered| offered.name.clone());
                    (known.name.clone(), picked)
                },
            );
        let choose = Workspace::dispatch(
            Op::Thread(ThreadOp::Option {
                id: self.thread.clone(),
                option,
                value,
            }),
            cx,
        );
        cx.spawn(async move |this, cx| {
            let Err(error) = choose.await else {
                return;
            };
            _ = this.update(cx, |this, cx| {
                this.notice = Some(ComposerNote::failed(format!(
                    "Could not change {name} to {picked}: {error}"
                )));
                cx.notify();
            });
        })
        .detach();
    }
}

const ARCHIVED: &str = "This thread is archived";

pub(super) struct Shown {
    turn: Turn,
    ready: bool,
    focused: bool,
    pub(super) archived: bool,
}

impl Shown {
    pub(super) fn chip(&self) -> bool {
        self.turn.running() && !self.archived
    }
}

#[derive(Clone, Copy)]
enum Turn {
    Waiting,
    Answering,
    Stopped,
}

impl Turn {
    fn of(answering: bool, running: bool) -> Self {
        if answering {
            Self::Answering
        } else if running {
            Self::Waiting
        } else {
            Self::Stopped
        }
    }

    fn running(self) -> bool {
        !matches!(self, Self::Stopped)
    }
}

// One box per thread on screen: the center's chat owns it, else the first embed. The first embed
// shows the way to the center's box when the center has it; any other embed draws nothing.
pub(super) fn bottom(
    view: &mut ChatView,
    answering: bool,
    running: bool,
    window: &mut Window,
    cx: &mut Context<ChatView>,
) -> AnyElement {
    if view.place == embed::Place::Center {
        return composer(view, answering, running, window, cx);
    }
    if embed::boxed(&view.thread, cx).is_some_and(|owner| owner != cx.entity()) {
        return div().into_any_element();
    }
    if embed::centered(view, cx).is_some() {
        return embed::reply_in_center(&view.kagan);
    }
    composer(view, answering, running, window, cx)
}

pub(super) fn composer(
    view: &mut ChatView,
    answering: bool,
    running: bool,
    window: &mut Window,
    cx: &mut Context<ChatView>,
) -> AnyElement {
    let prompt = view.prompt.read(cx).value().to_string();
    let empty = prompt.trim().is_empty();
    let shown = Shown {
        turn: Turn::of(answering, running),
        ready: running
            && (!empty || !view.attachments.is_empty() || !view.thread_refs.is_empty())
            && view.sending.is_none(),
        focused: view.prompt.read(cx).focus_handle(cx).is_focused(window),
        archived: view.archived(cx),
    };
    let command = view.command_hint(&prompt).map(str::to_owned);
    let hint = match (shown.archived, shown.turn.running()) {
        (true, _) => ARCHIVED.to_owned(),
        (false, true) => command.unwrap_or_else(|| format!("Ask {}…", view.who(cx))),
        (false, false) => format!("{} Start it again to send.", end_line(view, cx)),
    };
    if view.prompt.read(cx).presentation().placeholder().as_ref() != hint.as_str() {
        view.prompt
            .update(cx, |p, cx| p.set_placeholder(hint.clone(), window, cx));
    }
    let cards = super::above::stack(view, window, cx);
    let queued = super::queue::rows(view, cx);
    drop_popover(view, &shown, window, cx);
    let place = place(view, &shown, &hint, window, cx);
    let picker = super::picker::card(view, &cx.weak_entity(), cx);
    // Column width is measured at paint, so defer a notify to rewrap the prompt on the next frame.
    let prompt = view.prompt.clone();
    let measured = cx.weak_entity();
    v_flex()
        .flex_none()
        .px(px(space(SpaceStep::Lg, cx)))
        .pb(px(space(SpaceStep::Lg, cx)))
        .on_children_prepainted(move |bounds: Vec<Bounds<Pixels>>, _, cx| {
            let width = bounds.first().map(|column| column.size.width.as_f32());
            _ = measured.update(cx, |this, cx| {
                if this.column == width {
                    return;
                }
                this.column = width;
                prompt.update(cx, |prompt, cx| {
                    prompt.set_auto_grow(1, super::BOX_ROWS, cx);
                });
                let view = cx.entity_id();
                cx.defer(move |cx| cx.notify(view));
            });
        })
        .child(
            v_flex()
                .id("chat-column")
                .ui_container()
                .max_w(px(COLUMN))
                .mx_auto()
                .w_full()
                .gap(px(space(SpaceStep::Sm, cx)))
                .children(cards)
                .children(queued)
                .children(picker)
                .child(place)
                .children(context_row(view, window, cx)),
        )
        .into_any_element()
}

// A card open over the box goes when its reason does: a question or a stopped turn takes the
// box's place, so the popover never covers the card that replaced it.
fn drop_popover(
    view: &mut ChatView,
    shown: &Shown,
    window: &mut Window,
    cx: &mut Context<ChatView>,
) {
    let asked = view.asked(cx).is_some();
    let question = view.question(cx).is_some();
    let drop = match &view.popover {
        Some(super::ActivePopover::Option(_)) => asked || question || shown.archived,
        Some(super::ActivePopover::Composer(super::ComposerMenu::Mode(_))) => {
            asked || question || !shown.chip()
        }
        Some(super::ActivePopover::Composer(super::ComposerMenu::Attach)) => question,
        Some(super::ActivePopover::Project(_)) => asked || question,
        Some(super::ActivePopover::Picker(_)) | None => false,
    };
    if drop {
        view.popover = None;
        if !question {
            let focus = view.prompt.read(cx).focus_handle(cx);
            window.defer(cx, move |window, cx| window.focus(&focus, cx));
        }
    }
}

fn place(
    view: &mut ChatView,
    shown: &Shown,
    hint: &str,
    window: &mut Window,
    cx: &mut Context<ChatView>,
) -> AnyElement {
    let asked = view.asked(cx);
    let question = view.question(cx);
    match (asked, question) {
        (Some((asked, total)), _) => {
            view.asking = true;
            if view.picker().is_some() {
                view.popover = None;
            }
            asked_card(view, asked, total, window, cx)
        }
        (None, Some((asked, draft, collapsed))) => {
            view.asking = true;
            if view.picker().is_some() {
                view.popover = None;
            }
            crate::kagan::ask_card::card(
                &asked,
                &draft,
                collapsed,
                &view.kagan,
                crate::kagan::ask_card::Place::Dock,
                window,
                cx,
            )
        }
        _ => boxed(
            view,
            shown,
            hint,
            controls_revealed(view, window, cx),
            window,
            cx,
        ),
    }
}

fn asked_card(
    view: &ChatView,
    mut asked: PendingInteraction,
    total: usize,
    window: &mut Window,
    cx: &mut Context<ChatView>,
) -> AnyElement {
    if total > 1 {
        asked.title = format!("{} · {} more waiting", asked.title, total - 1);
    }
    let (title, runs_in) = view.approval_detail(&asked.id, cx);
    card::approval_card(
        &asked,
        title.as_deref(),
        runs_in,
        &cx.weak_entity(),
        window,
        cx,
    )
}

fn boxed(
    view: &mut ChatView,
    shown: &Shown,
    hint: &str,
    revealed: bool,
    window: &mut Window,
    cx: &mut Context<ChatView>,
) -> AnyElement {
    let border = if shown.focused {
        cx.theme().ring
    } else {
        cx.theme().input
    };
    let empty = view.prompt.read(cx).value().trim().is_empty();
    let stopped = (!shown.turn.running() && !empty).then(|| {
        if shown.archived {
            "This thread is archived.".to_owned()
        } else {
            end_line(view, cx)
        }
    });
    let note = view
        .notice
        .clone()
        .or_else(|| view.page_problem().map(ComposerNote::failed))
        .or_else(|| stopped.map(ComposerNote::needs))
        .or_else(|| {
            view.command_hint(&view.prompt.read(cx).value())
                .map(ComposerNote::hint)
        });
    let refs = super::refs::row(&view.thread_refs, window, cx);
    let handoff = super::handoff::bar(view, window, cx);
    v_flex()
        .id("chat-box")
        .group("chat-box")
        .ui_container()
        .w_full()
        .p(px(space(SpaceStep::Md, cx)))
        .border_1()
        .border_color(border)
        .rounded(cx.theme().radius)
        .bg(cx.theme().secondary)
        .capture_action(cx.listener(|this, _: &Paste, window, cx| this.paste_files(window, cx)))
        .capture_key_down(
            cx.listener(|this, event: &gpui_kit::KeyDownEvent, window, cx| {
                if event.keystroke.key.eq_ignore_ascii_case("v")
                    && event.keystroke.modifiers.secondary(cx)
                {
                    this.paste_files(window, cx);
                }
            }),
        )
        .on_drop(
            cx.listener(|this, paths: &gpui_kit::ExternalPaths, window, cx| {
                this.take_drop(paths, window, cx);
            }),
        )
        .children(handoff)
        .children(refs)
        .child(area(
            view,
            shown.archived || (!shown.turn.running() && view.handoff.is_none()),
            hint,
            cx,
        ))
        .children(super::attach::row(view, window, cx))
        .children(note.map(|note| {
            let facts = crate::ui_registry::Facts::label(note.tone().word(), note.text());
            control(
                "chat-note",
                facts,
                crate::design::note::line("chat-note-line", &note, cx),
            )
            .into_any_element()
        }))
        .child(toolbar(view, shown, revealed, window, cx))
        .into_any_element()
}

fn area(
    view: &ChatView,
    stopped: bool,
    hint: &str,
    cx: &mut Context<ChatView>,
) -> impl IntoElement {
    let value = view.prompt.read(cx).value().to_string();
    div()
        .relative()
        .overflow_hidden()
        .pb(px(space(SpaceStep::Sm, cx)))
        .child(
            div()
                .id("chat-prompt")
                .ui_observe_as(Facts {
                    role: Role::TextInput,
                    name: "Prompt".into(),
                    value: Some(value.into()),
                    disabled: stopped,
                    selected: None,
                    focus: Some(view.prompt.read(cx).focus_handle(cx)),
                    hint: Some(hint.into()),
                })
                .child(
                    Textarea::new(&view.prompt)
                        .bordered(false)
                        .appearance(false)
                        .readonly(stopped)
                        .text_size(px(crate::theme::type_body(cx)))
                        .small(),
                ),
        )
}

fn toolbar(
    view: &mut ChatView,
    shown: &Shown,
    revealed: bool,
    window: &mut Window,
    cx: &mut Context<ChatView>,
) -> AnyElement {
    let menu = if shown.turn.running() || shown.archived {
        None
    } else {
        more(view, window, cx)
    };
    let action = action(view, shown, window, cx);
    let controls_focus = view.controls_focus.clone();
    h_flex()
        .items_center()
        .gap(px(space(SpaceStep::Sm, cx)))
        .min_w_0()
        .child(
            div()
                .id("chat-controls")
                .track_focus(&controls_focus)
                .flex()
                .items_center()
                .gap_sm(cx)
                .min_w_0()
                .when(!revealed, |row| row.opacity(0.))
                .group_hover("chat-box", |row| row.opacity(alpha::SHOWN))
                .children(super::attach::plus(view, shown, window, cx))
                .children(super::mode::controls(view, shown, window, cx))
                .children(crate::kagan::header::prompt(window, cx))
                .children(menu)
                .ui_observe_as(Facts {
                    role: Role::Group,
                    value: Some(if revealed { "shown" } else { "hidden" }.into()),
                    ..Facts::button("Composer controls")
                }),
        )
        .child(div().flex_1())
        .children(action)
        .into_any_element()
}

fn controls_revealed(view: &ChatView, window: &mut Window, cx: &mut Context<ChatView>) -> bool {
    if view.popover.is_some() {
        return true;
    }
    view.prompt.read(cx).focus_handle(cx).is_focused(window)
        || view.controls_focus.contains_focused(window, cx)
}

fn more(view: &ChatView, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
    let thread = view.thread.clone();
    let reuse = crate::kagan::start::Reuse::of(&thread, cx).is_some();
    let recovery = Workspace::global(cx).read(cx).recovery(&thread);
    if !reuse && !recovery {
        return None;
    }
    let focus = crate::kagan::tab_stop(window, cx, "chat-more-focus");
    let kagan = view.kagan.clone();
    Some(
        design::Button::quiet("chat-more", "More")
            .icon(IconName::Ellipsis)
            .tooltip("More")
            .focus(&focus)
            .menu(move |menu, _, _| {
                let menu = if reuse {
                    let thread = thread.clone();
                    let kagan = kagan.clone();
                    menu.item(
                        PopupMenuItem::element(|_, _| {
                            menu_item("chat-new-thread", "New thread here…")
                        })
                        .on_click(move |_, window, cx| {
                            let thread = thread.clone();
                            _ = kagan.update(cx, |kagan, cx| {
                                kagan.new_thread_here(&thread, window, cx);
                            });
                        }),
                    )
                } else {
                    menu
                };
                if recovery {
                    menu.item(
                        PopupMenuItem::element(|_, _| {
                            menu_item("chat-save-diagnostics", "Save diagnostics")
                        })
                        .on_click(dispatch(SaveDiagnostics)),
                    )
                } else {
                    menu
                }
            })
            .into_any_element(),
    )
}

fn action(
    view: &mut ChatView,
    shown: &Shown,
    window: &mut Window,
    cx: &mut Context<ChatView>,
) -> Option<AnyElement> {
    if shown.archived {
        return None;
    }
    if view.handoff.is_some() {
        return Some(super::handoff::submit_button(view, window, cx));
    }
    if matches!(view.thread_state(cx), Some((ThreadStatus::Stopping, _))) {
        let focus = crate::kagan::tab_stop(window, cx, "chat-stopping-focus");
        return Some(
            design::Button::secondary("chat-stopping", "Stopping…")
                .disabled("Stopping…")
                .focus(&focus)
                .into_any_element(),
        );
    }
    if matches!(shown.turn, Turn::Answering) {
        let stop_focus = crate::kagan::tab_stop(window, cx, "chat-stop-focus");
        let stop_tip = crate::kagan::controls::tip("Stop", &crate::kagan::StopThread, cx);
        return Some(
            h_flex()
                .items_center()
                .gap(px(space(SpaceStep::Sm, cx)))
                .child(reported(
                    "chat-stop",
                    Facts {
                        focus: Some(stop_focus.clone()),
                        hint: Some(stop_tip.clone().into()),
                        ..Facts::button("Stop")
                    },
                    design::IconButton::new("chat-stop-button", IconName::CircleStop, "Stop")
                        .tooltip(stop_tip)
                        .focus(&stop_focus)
                        .on_click(cx.listener(|this, _, window, cx| this.stop(window, cx))),
                ))
                .child(send(view, shown, window, cx))
                .into_any_element(),
        );
    }
    if !shown.turn.running() {
        let focus = crate::kagan::tab_stop(window, cx, "chat-start-again-focus");
        return Some(
            design::Button::primary("chat-start-again", "Start again")
                .tooltip("Start the agent again in this thread")
                .focus(&focus)
                .on_click(cx.listener(|this, _, window, cx| this.start_again(window, cx)))
                .into_any_element(),
        );
    }
    Some(send(view, shown, window, cx))
}

fn send(
    view: &mut ChatView,
    shown: &Shown,
    window: &mut Window,
    cx: &mut Context<ChatView>,
) -> AnyElement {
    let steer = if cfg!(target_os = "macos") {
        "Cmd+Enter"
    } else {
        "Ctrl+Enter"
    };
    let tip = if shown.turn.running() {
        format!("Send (Enter) waits for the reply to end. {steer} steers it now.")
    } else {
        "Send (Enter). Shift+Enter adds a line.".to_owned()
    };
    let focus = crate::kagan::tab_stop(window, cx, "chat-send-focus");
    // Ready, the button takes the theme's action; with nothing to send it keeps a 1-point `line`
    // ring and its arrow in the disabled ink, so the quiet slot never reads as the box.
    let button = if view.sending.is_some() {
        design::IconButton::primary("chat-send-button", IconName::ArrowUp, "Send")
            .tooltip(tip)
            .focus(&focus)
            .loading()
            .into_any_element()
    } else if shown.ready {
        design::IconButton::primary("chat-send-button", IconName::ArrowUp, "Send")
            .tooltip(tip)
            .focus(&focus)
            .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx)))
            .into_any_element()
    } else {
        h_flex()
            .id("chat-send-button")
            .size(px(design::fixed::ICON_SLOT))
            .items_center()
            .justify_center()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(cx.theme().border)
            .text_color(crate::theme::disabled_ink(cx))
            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            .track_focus(&focus)
            .child(Icon::new(IconName::ArrowUp).xsmall())
            .into_any_element()
    };
    reported(
        "chat-send",
        Facts {
            disabled: !shown.ready,
            focus: Some(focus),
            ..Facts::button("Send")
        },
        button,
    )
    // The button has no outer padding of its own, so it takes the chip's 8px to land on the line
    // the text and the chip's icon share.
    .mr(px(space(SpaceStep::Sm, cx)))
    .into_any_element()
}

impl ChatView {
    pub(super) fn folder(&self, cx: &App) -> Option<PathBuf> {
        let workspace = Workspace::global(cx);
        let workspace = workspace.read(cx);
        let thread = workspace.thread(&self.thread)?;
        let record = thread.read(cx).record();
        let path = match record.environment_id.as_ref() {
            Some(id) => workspace.environment(id)?.read(cx).record().path.clone(),
            None => workspace
                .project(&record.project_id)?
                .read(cx)
                .record()
                .path
                .clone(),
        };
        Some(path)
    }

    fn place(&self, cx: &App) -> Option<(SharedString, Option<SharedString>)> {
        let workspace = Workspace::global(cx);
        let workspace = workspace.read(cx);
        let thread = workspace.thread(&self.thread)?;
        let thread = thread.read(cx);
        let place = super::super::place::of(thread.record(), cx)?;
        Some((place.folder(), place.branch()))
    }

    #[cfg(test)]
    pub(crate) fn pretend_sending(&mut self, cx: &mut Context<Self>) {
        self.sending = Some(cx.spawn(async move |_, _| std::future::pending::<()>().await));
        cx.notify();
    }
}

pub(super) fn empty_text(view: &ChatView, cx: &App) -> String {
    let who = view.who(cx);
    if matches!(view.thread_state(cx), Some((ThreadStatus::Starting, _))) {
        return format!("Starting {who}…");
    }
    view.place(cx).map_or_else(
        || format!("{who} is ready."),
        |(folder, _)| format!("{who} is ready in {folder}."),
    )
}

fn end_line(view: &ChatView, cx: &App) -> String {
    let who = view.who(cx);
    let workspace = Workspace::global(cx);
    let workspace = workspace.read(cx);
    match workspace.stopped_line(&view.thread) {
        Some(line) => format!("{who} {line}"),
        None => workspace
            .end_line(&view.thread)
            .unwrap_or_else(|| format!("{who} is not running.")),
    }
}

fn context_row(
    view: &mut ChatView,
    window: &mut Window,
    cx: &mut Context<ChatView>,
) -> Option<AnyElement> {
    let branch = view.place(cx).and_then(|(_, branch)| branch);
    let usage = view.transcript.usage;
    let project = super::project::chip(view, window, cx);
    if branch.is_none() && usage.is_none() && project.is_none() {
        return None;
    }
    Some(
        h_flex()
            .id("chat-context")
            .ui_container()
            .items_center()
            .gap(px(space(SpaceStep::Sm, cx)))
            .px(px(space(SpaceStep::Xs, cx)))
            .type_caption(cx)
            .text_color(cx.theme().muted_foreground)
            .children(project)
            .children(branch.map(|branch| {
                h_flex()
                    .id("chat-branch")
                    .ui_observe_as(Facts::label("Branch", branch.clone()))
                    .items_center()
                    .gap(px(space(SpaceStep::Xs, cx)))
                    .child(Icon::new(IconName::GitBranch).xsmall())
                    .child(
                        div()
                            .max_w(px(geo::BRANCH_MAX))
                            .text_ellipsis()
                            .child(branch),
                    )
                    .into_any_element()
            }))
            .child(div().flex_1())
            .children(usage.map(|(used, size)| usage_gauge(used, size)))
            .into_any_element(),
    )
}

fn usage_gauge(used: u64, size: u64) -> AnyElement {
    let text = format!("{} / {}", ChatView::compact(used), ChatView::compact(size));
    let sentence = format!(
        "{} of {} tokens in context",
        ChatView::compact(used),
        ChatView::compact(size)
    );
    let tip = sentence.clone();
    div()
        .id("chat-usage")
        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        .ui_observe_as(Facts::label(sentence, text.clone()))
        .child(text)
        .into_any_element()
}
