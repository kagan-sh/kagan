use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Textarea;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Disableable as _, Icon, Placement, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Bounds, Context, Focusable as _, InteractiveElement as _, IntoElement,
    MouseButton, ParentElement as _, Pixels, Role, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window, div, px,
};
use kg_core::Workspace;
use kg_domain::{Op, PendingInteraction, ThreadOp, ThreadStatus};
use std::path::PathBuf;

use super::ChatView;
use super::card;
use super::embed;
use crate::design::note::ComposerNote;
use crate::kagan::SaveDiagnostics;
use crate::kagan::controls::{control, dispatch, menu_item, reported};
use crate::theme::{SpaceScale as _, TypeScale as _};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

pub(super) const COLUMN: f32 = 760.;

impl ChatView {
    // One of the agent's modes or options, from the chip's menu. A refusal stays with the box.
    pub(super) fn choose(&mut self, option: String, value: String, cx: &mut Context<Self>) {
        // The refusal names the group and the value the person chose, so it says what did not
        // change rather than only which group did.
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
        ready: running && (!empty || !view.attachments.is_empty()) && view.sending.is_none(),
        focused: view.prompt.read(cx).focus_handle(cx).is_focused(window),
        archived: view.archived(cx),
    };
    // The box's hint says what it takes, or how to get the agent back, so a stopped box never
    // looks like it can send. A picked command's hint says what the command takes. Read-only, the
    // area keeps the draft and takes no typing.
    let command = view.command_hint(&prompt).map(str::to_owned);
    let hint = match (shown.archived, shown.turn.running()) {
        (true, _) => ARCHIVED.to_owned(),
        (false, true) => command.unwrap_or_else(|| format!("Ask {}…", view.who(cx))),
        (false, false) => format!("{} Start it again to send.", end_line(view, cx)),
    };
    let stale = view.prompt.read(cx).presentation().placeholder().as_ref() != hint.as_str();
    if stale {
        view.prompt.update(cx, |prompt, cx| {
            prompt.set_placeholder(hint.clone(), window, cx);
        });
    }
    let cards = super::above::stack(view, window, cx);
    let queued = super::queue::rows(view, cx);
    let asked = view.asked(cx);
    let question = view.question(cx);
    let revealed = controls_revealed(view, window, cx);
    // The popover belongs to the control it covers: the model card and the mode card go when
    // that control goes, and a question's card takes the box, so every menu over it goes too.
    // The draft takes the keyboard back unless the question's card owns it.
    if asked.is_some() || question.is_some() || !shown.chip() {
        let model = view.option_menu.take().is_some();
        let mode = view
            .composer_menu
            .take_if(|menu| matches!(menu, super::ComposerMenu::Mode(_)))
            .is_some();
        let attach = question.is_some() && view.composer_menu.take().is_some();
        if (model || mode || attach) && question.is_none() {
            let focus = view.prompt.read(cx).focus_handle(cx);
            window.defer(cx, move |window, cx| window.focus(&focus, cx));
        }
    }
    let place = match (asked, question) {
        (Some((asked, total)), _) => {
            view.asking = true;
            // The card is the one thing to do, so a list left open over the box goes with it.
            view.picker = None;
            asked_card(view, asked, total, window, cx)
        }
        (None, Some((asked, draft, collapsed))) => {
            view.asking = true;
            // One panel at a time: the question closes the lists over the box.
            view.picker = None;
            crate::kagan::ask_card::card(&asked, &draft, collapsed, &view.kagan, window, cx)
        }
        _ => boxed(view, &shown, &hint, revealed, window, cx),
    };
    let picker = super::picker::card(view, &cx.weak_entity(), cx);
    // The box reads its column at paint. A restored draft or a sidebar that moved rewraps the
    // text there, so the rows measured in this frame are the next one's: ask for that frame.
    let prompt = view.prompt.clone();
    let measured = cx.weak_entity();
    v_flex()
        .flex_none()
        .px_4()
        .pb_4()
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
                .gap_2()
                .children(cards)
                .children(queued)
                .children(picker)
                .child(place)
                .children(context_row(view, cx)),
        )
        .into_any_element()
}

// A permission takes the box's place: one thing to do, in one place, and the draft stays kept.
fn asked_card(
    view: &ChatView,
    mut asked: PendingInteraction,
    total: usize,
    window: &mut Window,
    cx: &mut Context<ChatView>,
) -> AnyElement {
    if total > 1 {
        asked.title = format!("{} · 1 of {total}", asked.title);
    }
    let (title, worktree) = view.approval_detail(&asked.id, cx);
    card::approval_card(
        &asked,
        title.as_deref(),
        worktree,
        &cx.weak_entity(),
        window,
        cx,
    )
}

// The box is one unit: the text, files, note and bar draw in one place.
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
    // An empty stopped box says how it ended in its placeholder, under its own words. The note
    // shows only when a draft hides that placeholder.
    let empty = view.prompt.read(cx).value().trim().is_empty();
    let stopped = (!shown.turn.running() && !empty).then(|| {
        if shown.archived {
            "This thread is archived.".to_owned()
        } else {
            end_line(view, cx)
        }
    });
    // One note: a real failure or a hint the person just earned, else the line saying what the
    // box needs before it can send, else the picked command's hint.
    let note = view
        .notice
        .clone()
        .or_else(|| view.page_problem().map(ComposerNote::failed))
        .or_else(|| stopped.map(ComposerNote::needs))
        .or_else(|| {
            view.command_hint(&view.prompt.read(cx).value())
                .map(ComposerNote::hint)
        });
    v_flex()
        .id("chat-box")
        .group("chat-box")
        .ui_container()
        .w_full()
        .px_3()
        .pt_3()
        .pb_3()
        .border_1()
        .border_color(border)
        .rounded(cx.theme().radius)
        .bg(cx.theme().secondary)
        .capture_key_down(
            cx.listener(|this, event: &gpui_kit::KeyDownEvent, window, cx| {
                if event.keystroke.key.eq_ignore_ascii_case("v")
                    && event.keystroke.modifiers.secondary(cx)
                {
                    this.paste_files(window, cx);
                }
            }),
        )
        // The kit's Copy would take the box's words without a word of feedback.
        .capture_action(
            cx.listener(|this, _: &gpui_kit::component::input::Copy, _, cx| {
                if this.copy_selected(cx) {
                    cx.stop_propagation();
                }
            }),
        )
        .on_drop(
            cx.listener(|this, paths: &gpui_kit::ExternalPaths, window, cx| {
                this.take_drop(paths, window, cx);
            }),
        )
        // The box's own release copies its selection; a drag that began in the transcript is
        // the transcript's, and it ends its own selection from there.
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|this, _, window, cx| {
                if this.copying.pressed {
                    this.copied_release(window, cx);
                }
            }),
        )
        // A release past the box, over the activity strip, ends its selection in the capture phase.
        .on_mouse_up_out(
            MouseButton::Left,
            cx.listener(|this, _, window, cx| {
                if this.copying.pressed {
                    this.copied_release(window, cx);
                }
            }),
        )
        .child(area(view, !shown.turn.running(), hint, cx))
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
    div().relative().overflow_hidden().pb_2().child(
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
            // A press on the words arms the copy; a press on Send or a chip is not a selection.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.pressed_in_box()),
            )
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
        more(view, cx)
    };
    let action = action(view, shown, window, cx);
    h_flex()
        .items_center()
        .gap_2()
        .min_w_0()
        .child(
            div()
                .id("chat-controls")
                .flex()
                .items_center()
                .gap_sm(cx)
                .min_w_0()
                .when(!revealed, |row| row.opacity(0.))
                .group_hover("chat-box", |row| row.opacity(1.))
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

// Attach, mode and model wait for the pointer or for focus inside the box; Send never does.
fn controls_revealed(view: &ChatView, window: &mut Window, cx: &mut Context<ChatView>) -> bool {
    if view.picker.is_some() || view.composer_menu.is_some() || view.option_menu.is_some() {
        return true;
    }
    let mut held = vec![
        crate::kagan::tab_stop(window, cx, "chat-attach-focus"),
        crate::kagan::tab_stop(window, cx, "chat-model-chip-focus"),
    ];
    held.extend(view.transcript.options.iter().map(|option| {
        crate::kagan::tab_stop(window, cx, format!("chat-option-{}-focus", option.id))
    }));
    view.prompt.read(cx).focus_handle(cx).is_focused(window)
        || held.iter().any(|focus| focus.is_focused(window))
}

fn more(view: &ChatView, cx: &App) -> Option<AnyElement> {
    let thread = view.thread.clone();
    let reuse = crate::kagan::start::Reuse::of(&thread, cx).is_some();
    let recovery = Workspace::global(cx).read(cx).recovery(&thread);
    if !reuse && !recovery {
        return None;
    }
    let kagan = view.kagan.clone();
    Some(
        control(
            "chat-more",
            Facts::button("More"),
            Button::new("chat-more-button")
                .small()
                .ghost()
                .icon(IconName::Ellipsis)
                .accessibility_label("More")
                .tooltip("More")
                .tooltip_placement(Placement::Right)
                .dropdown_menu(move |menu, _, _| {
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
                }),
        )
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
    // A stop is on its way; the action place says so rather than repeating the state word.
    if matches!(view.thread_state(cx), Some((ThreadStatus::Stopping, _))) {
        let focus = crate::kagan::tab_stop(window, cx, "chat-stopping-focus");
        return Some(
            reported(
                "chat-stopping",
                Facts {
                    disabled: true,
                    focus: Some(focus.clone()),
                    ..Facts::button("Stopping…")
                },
                Button::new("chat-stopping-button")
                    .small()
                    .label("Stopping…")
                    .disabled(true)
                    .track_focus(&focus),
            )
            .into_any_element(),
        );
    }
    if matches!(shown.turn, Turn::Answering) {
        // Two things to do while the agent answers: end the reply, or send this message anyway.
        // Send waits its turn and Cmd+Enter steers it first, both said in its tooltip.
        let cancel_focus = crate::kagan::tab_stop(window, cx, "chat-cancel-focus");
        return Some(
            h_flex()
                .items_center()
                .gap_2()
                .child(reported(
                    "chat-cancel",
                    Facts {
                        focus: Some(cancel_focus.clone()),
                        ..Facts::button("Cancel")
                    },
                    Button::new("chat-cancel-button")
                        .small()
                        .ghost()
                        .icon(IconName::CircleStop)
                        .rounded(px(999.))
                        .accessibility_label("Cancel")
                        .tooltip("Cancel the agent's reply (Esc)")
                        .track_focus(&cancel_focus)
                        .on_click(cx.listener(|this, _, window, cx| this.cancel(window, cx))),
                ))
                .child(send(view, shown, window, cx))
                .into_any_element(),
        );
    }
    if !shown.turn.running() {
        let focus = crate::kagan::tab_stop(window, cx, "chat-start-again-focus");
        return Some(
            reported(
                "chat-start-again",
                Facts {
                    focus: Some(focus.clone()),
                    ..Facts::button("Start again")
                },
                Button::new("chat-start-again-button")
                    .small()
                    .primary()
                    .label("Start again")
                    .tooltip("Start the agent again in this thread")
                    .track_focus(&focus)
                    .on_click(cx.listener(|this, _, window, cx| this.start_again(window, cx))),
            )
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
    // The key that sends now is the platform's secondary modifier, so the tooltip names the key
    // the person actually presses.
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
    let button = Button::new("chat-send-button")
        .small()
        .icon(IconName::ArrowUp)
        .rounded(px(999.))
        .accessibility_label("Send")
        .tooltip(tip)
        .track_focus(&focus)
        .loading(view.sending.is_some())
        .disabled(!shown.ready)
        .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx)));
    // Ready, the round button takes the theme's action; with nothing to send it keeps a 1-point
    // `line` ring and its arrow in the disabled ink, so the quiet disc never reads as the box.
    let button = if shown.ready {
        button.primary()
    } else {
        button
            .ghost()
            .border_1()
            .border_color(cx.theme().border)
            .text_color(crate::theme::disabled_ink(cx))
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
    // The disc has no padding of its own, so it takes the chip's 8 px and lands on the line
    // the text and the chip's icon share.
    .mr_2()
    .into_any_element()
}

impl ChatView {
    // The folder the run works in, so a row names a file from it rather than by its whole path.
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

    // Where the run writes, and the branch a worktree names: a personal thread has a folder only.
    fn place(&self, cx: &App) -> Option<(SharedString, Option<SharedString>)> {
        let workspace = Workspace::global(cx);
        let workspace = workspace.read(cx);
        let thread = workspace.thread(&self.thread)?;
        let record = thread.read(cx).record();
        let Some(id) = record.environment_id.as_ref() else {
            let project = workspace.project(&record.project_id)?;
            let path = &project.read(cx).record().path;
            return Some((
                path.file_name()?.to_string_lossy().into_owned().into(),
                None,
            ));
        };
        let environment = workspace.environment(id)?;
        let environment = environment.read(cx).record();
        let name = environment.branch.clone().or_else(|| {
            environment
                .path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
        })?;
        Some((name.clone().into(), Some(name.into())))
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

// How the run ended, in the chat's own words: the agent's name says who stopped.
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

// The facts under the box: where the agent writes, and what its context costs. Nothing here
// repeats the header, the box's own action, or each other, so no bar ever draws empty.
fn context_row(view: &ChatView, cx: &App) -> Option<AnyElement> {
    let branch = view.place(cx).and_then(|(_, branch)| branch);
    let usage = view.transcript.usage;
    let copied = view.copying.said.is_some();
    if branch.is_none() && usage.is_none() && !copied {
        return None;
    }
    Some(
        h_flex()
            .id("chat-context")
            .ui_container()
            .items_center()
            .gap_2()
            .px_1()
            .type_caption(cx)
            .text_color(cx.theme().muted_foreground)
            .children(branch.map(|branch| {
                h_flex()
                    .id("chat-branch")
                    .ui_observe_as(Facts::label("Branch", branch.clone()))
                    .items_center()
                    .gap_1()
                    .child(Icon::new(IconName::GitBranch).xsmall())
                    .child(div().max_w(px(240.)).text_ellipsis().child(branch))
                    .into_any_element()
            }))
            .child(div().flex_1())
            .children(copied.then(|| {
                div()
                    .id("chat-copied")
                    .ui_observe_as(Facts::label("Copied", "Copied"))
                    .child("Copied")
                    .into_any_element()
            }))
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
