mod field;
pub(super) mod history;
pub(super) mod state;
mod words;

use crate::kagan::chat::composer::state::{Shown, Turn};
use crate::kagan::chat::view::{ActivePopover, BOX_ROWS, ChatView, ComposerMenu};
use field::{boxed, controls_revealed};
use gpui::{
    AnyElement, App, Bounds, Context, Focusable as _, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    div, px,
};
use kg_domain::{Op, PendingInteraction, ThreadOp, ThreadStatus};
use kg_kit::component::ActiveTheme as _;
use kg_kit::component::tooltip::Tooltip;
use kg_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use kg_kit::icons::IconName;
use std::path::PathBuf;
pub(super) use words::empty_text;
use words::{context_row, end_line};

use super::card;
use super::embed;
pub(super) use crate::design::geometry::composer::COLUMN;
use crate::design::{self, SpaceStep, note::ComposerNote, space};
use crate::kagan::controls::reported;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

impl ChatView {
    pub(super) fn choose(
        &mut self,
        option: String,
        value: String,
        action: Option<crate::kagan::PersonAction>,
        cx: &mut Context<Self>,
    ) {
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
        let op = Op::Thread(ThreadOp::Option {
            id: self.thread.clone(),
            option,
            value,
        });
        let choose = if kg_core::asks_person(&op) {
            let Some(action) = action else {
                self.notice = Some(ComposerNote::failed(format!(
                    "Could not change {name} to {picked}: {}",
                    kg_domain::UI_PERSON_ONLY
                )));
                cx.notify();
                return;
            };
            crate::kagan::dispatch::send_person_only(op, action, cx)
        } else {
            crate::kagan::dispatch::send(op, cx)
        };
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

impl Shown {
    pub(super) fn chip(&self) -> bool {
        self.turn.running() && !self.archived
    }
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
    if view.place == crate::kagan::chat::view::Place::Center {
        return composer(view, answering, running, window, cx);
    }
    if embed::boxed(&view.thread, cx).is_some_and(|owner| owner != cx.entity()) {
        return div().into_any_element();
    }
    if embed::centered(view, cx) {
        return embed::reply_in_center(cx.weak_entity());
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
    let hint = hint_of(view, running, cx);
    let cards = view
        .cards
        .read(cx)
        .has_cards()
        .then(|| view.cards.clone().into_any_element());
    let queued = super::queue::rows(view, cx);
    let place = place(view, &shown, &hint, window, cx);
    let picker = super::picker::card(view, &cx.weak_entity(), cx);
    let switch = super::mode_switch::banner(view, cx);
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
                    prompt.set_auto_grow(1, BOX_ROWS, cx);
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
                .children(switch)
                .child(place)
                .children(context_row(view, window, cx)),
        )
        .into_any_element()
}

fn hint_of(view: &ChatView, running: bool, cx: &App) -> String {
    if view.archived(cx) {
        return ARCHIVED.to_owned();
    }
    let prompt = view.prompt.read(cx).value().to_string();
    if running {
        view.command_hint(&prompt)
            .map_or_else(|| format!("Ask {}…", view.who(cx)), str::to_owned)
    } else {
        format!("{} Start it again to send.", end_line(view, cx))
    }
}

impl ChatView {
    pub(super) fn sync_placeholder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let hint = hint_of(self, self.running(cx), cx);
        if self.prompt.read(cx).presentation().placeholder().as_ref() == hint.as_str() {
            return;
        }
        self.prompt
            .update(cx, |prompt, cx| prompt.set_placeholder(hint, window, cx));
    }

    // A card open over the box goes when its reason does: a question or a stopped turn takes the
    // box's place, so the popover never covers the card that replaced it.
    pub(super) fn sync_overlays(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let asked = self.asked(cx).is_some();
        let question = self.waiting_question(cx);
        let archived = self.archived(cx);
        let chip = self.running(cx) && !archived;
        let drop = match &self.popover {
            Some(ActivePopover::Option(_)) => asked || question || archived,
            Some(ActivePopover::Composer(ComposerMenu::Mode(_))) => asked || question || !chip,
            Some(ActivePopover::Composer(ComposerMenu::Attach)) => question,
            Some(ActivePopover::Project(_)) => asked || question,
            Some(ActivePopover::Picker(_)) | None => false,
        };
        if drop {
            self.popover = None;
            if !question {
                self.frame.focus_prompt = true;
            }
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
        (Some((asked, total)), _) => asked_card(view, asked, total, window, cx),
        (None, Some((asked, draft, collapsed))) => crate::kagan::ask_card::card(
            &asked,
            &draft,
            collapsed,
            crate::kagan::ask_card::Host::Chat(&cx.weak_entity()),
            window,
            cx,
        ),
        _ => {
            let revealed = controls_revealed(view, window, cx);
            let action = action(view, shown, window, cx);
            boxed(view, shown, hint, revealed, action, window, cx)
        }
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
        let focus = crate::design::tab_stop(window, cx, "chat-stopping-focus");
        return Some(
            design::Button::secondary("chat-stopping", "Stopping…")
                .disabled("Stopping…")
                .focus(&focus)
                .into_any_element(),
        );
    }
    if matches!(shown.turn, Turn::Answering) {
        let cancel_focus = crate::design::tab_stop(window, cx, "chat-cancel-focus");
        return Some(
            h_flex()
                .items_center()
                .gap(px(space(SpaceStep::Sm, cx)))
                .child(reported(
                    "chat-cancel",
                    Facts {
                        focus: Some(cancel_focus.clone()),
                        ..Facts::button("Cancel")
                    },
                    design::IconButton::new("chat-cancel-button", IconName::CircleStop, "Cancel")
                        .tooltip("Cancel the agent's reply (Esc)")
                        .focus(&cancel_focus)
                        .on_click(cx.listener(|this, _, window, cx| this.cancel(window, cx))),
                ))
                .child(send(view, shown, window, cx))
                .into_any_element(),
        );
    }
    if !shown.turn.running() {
        let focus = crate::design::tab_stop(window, cx, "chat-start-again-focus");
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

fn send_tip(answering: bool, steer: &str) -> String {
    if answering {
        format!("Send (Enter) waits for the reply to end. {steer} steers it now.")
    } else {
        "Send (Enter). Shift+Enter adds a line.".to_owned()
    }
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
    let tip = send_tip(
        matches!(
            shown.turn,
            crate::kagan::chat::composer::state::Turn::Answering
        ),
        steer,
    );
    let focus = crate::design::tab_stop(window, cx, "chat-send-focus");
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
            .on_click(cx.listener(|this, event, window, cx| {
                this.submit(|| crate::kagan::PersonAction::from_click(event), window, cx);
            }))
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
        let client = crate::HostClient::global(cx);
        let thread = client.thread(&self.thread, cx)?;
        let path = match thread.environment_id.as_ref() {
            Some(id) => client.environment(id, cx)?.path,
            None => client.project(&thread.project_id, cx)?.path,
        };
        Some(path)
    }

    fn place(&self, cx: &App) -> Option<(SharedString, Option<SharedString>)> {
        let thread = crate::HostClient::global(cx).thread(&self.thread, cx)?;
        let place = crate::kagan::place::of(&thread, cx)?;
        Some((place.folder(), place.branch()))
    }

    #[cfg(test)]
    pub(crate) fn pretend_sending(&mut self, cx: &mut Context<Self>) {
        self.sending = Some(cx.spawn(async move |_, _| std::future::pending::<()>().await));
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::send_tip;

    #[test]
    fn an_idle_box_never_says_send_waits_for_the_reply() {
        assert_eq!(
            send_tip(false, "Cmd+Enter"),
            "Send (Enter). Shift+Enter adds a line."
        );
        assert!(
            send_tip(true, "Cmd+Enter").starts_with("Send (Enter) waits for the reply to end.")
        );
    }
}
