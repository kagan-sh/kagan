mod chips;
mod menu;

use crate::kagan::chat::ids;
pub(super) use chips::file_chips;
pub(super) use menu::Menu;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, ClipboardItem, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, Styled as _, WeakEntity, Window, div, px, relative,
};
use kg_domain::{Attachment, Role, ThreadId, Timestamp};
use kg_kit::base::SelectableText;
use kg_kit::component::ActiveTheme as _;
use kg_kit::component::menu::ContextMenuExt as _;
use kg_kit::component::{h_flex, v_flex};

use super::composer;
use crate::design::{IconButton, SpaceStep, prose, space};
use crate::kagan::chat::part::model::Staged;
use crate::kagan::chat::view::ChatView;
use crate::kagan::controls::control;
use crate::theme::{FOCUS_WIDTH, TypeScale as _, quiet_ink};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

#[derive(Clone, Copy)]
pub(super) struct Said<'a> {
    pub(super) id: u64,
    pub(super) role: Role,
    pub(super) text: &'a SharedString,
    pub(super) refs: &'a [ThreadId],
    pub(super) staged: &'a [Staged],
    pub(super) clock: &'a SharedString,
    pub(super) who: &'a str,
    pub(super) thread: &'a ThreadId,
    pub(super) ending: prose::Ending,
    pub(super) chat: &'a WeakEntity<ChatView>,
}

pub(super) fn message_view(
    said: Said<'_>,
    menu: Menu,
    focus: FocusHandle,
    available: Option<f32>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let Said {
        id,
        role,
        text,
        refs,
        staged,
        clock,
        who,
        ending,
        ..
    } = said;
    let user = role == Role::User;
    let element = ids::named("message", id);
    let focused = focus.is_focused(window);
    let copied = text.clone();
    let wording = words(said, available, cx);
    let files = file_chips(id, refs, staged, said.chat, window, cx);
    let cards: Vec<&Staged> = staged
        .iter()
        .filter(|item| match &item.attachment {
            Attachment::Image { .. } => true,
            Attachment::File { uri, .. } => !uri.starts_with("file://"),
            Attachment::Mention { .. } => false,
        })
        .collect();
    let cards = super::attach::sent(&cards, cx);
    let hover = Hover {
        clock: clock.clone(),
        text: text.clone(),
        place: Chip::of(available, ending),
        user,
        focused,
        menu: menu.clone(),
    };
    let body = if user {
        bubble(id, cards, wording, files, hover, available, cx)
    } else {
        let hover = hover_actions(id, hover, cx);
        v_flex()
            .gap(px(space(SpaceStep::Xs, cx)))
            .children(cards)
            .when_some(wording, gpui::ParentElement::child)
            .children(files)
            .child(hover)
            .when(ending == prose::Ending::Block, |column| {
                column.pb(px(
                    crate::theme::control_height(cx) + space(SpaceStep::Xs, cx)
                ))
            })
            .into_any_element()
    };
    div()
        .id(element)
        .relative()
        .group("chat-message")
        .track_focus(&focus)
        .tab_stop(true)
        .on_key_down(move |event: &gpui::KeyDownEvent, _, cx| {
            if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                cx.write_to_clipboard(ClipboardItem::new_string(copied.to_string()));
            }
        })
        .ui_observe_as(Facts {
            focus: Some(focus),
            ..Facts::label(format!("{who}, {clock}"), text.clone())
        })
        .child(body)
        .when(focused && !user, |message| {
            message.child(ring(crate::theme::radius(cx), cx))
        })
        .context_menu(move |popup, window, cx| menu.clone().build(popup, window, cx))
        .into_any_element()
}

fn words(said: Said<'_>, available: Option<f32>, cx: &mut App) -> Option<AnyElement> {
    let Said {
        id,
        role,
        text,
        thread,
        chat,
        ..
    } = said;
    if text.trim().is_empty() {
        return None;
    }
    let user = role == Role::User;
    let (width, blocks) = match available.map(|width| width.min(composer::COLUMN)) {
        Some(width) if !user => (prose::MEASURE.min(width), prose::Blocks::Column(width)),
        _ => (prose::MEASURE, prose::Blocks::Box),
    };
    Some(
        div()
            .id(ids::named("message-words", id))
            .relative()
            .w_full()
            .min_w_0()
            .when(!user, |words| words.max_w(px(width)))
            .type_body(cx)
            .line_height(relative(prose::LINE_HEIGHT))
            .text_color(cx.theme().foreground)
            .child(words_view(id, text, thread, chat, blocks, cx))
            .ui_container()
            .into_any_element(),
    )
}

fn words_view(
    id: u64,
    text: &SharedString,
    thread: &ThreadId,
    chat: &WeakEntity<ChatView>,
    blocks: prose::Blocks,
    cx: &App,
) -> AnyElement {
    let view = prose::view(
        format!("chat-message-md-{id}"),
        text.clone(),
        ids::order(id, 0, 0),
        blocks,
        cx,
    );
    #[cfg(feature = "desktop")]
    {
        let view = crate::kagan::browser::links::chat_links(view, chat);
        let column = match blocks {
            prose::Blocks::Box => return view.into_any_element(),
            prose::Blocks::Column(width) => width,
        };
        let prototype_thread = thread.clone();
        view.markdown_block_parser(move |node, parse| {
            super::prototype::claim(node, parse, &prototype_thread, id)
        })
        .markdown_block_renderer(super::prototype::NAME, move |node, window, cx| {
            div()
                .w(px(column))
                .child(super::prototype::draw(node, window, cx))
        })
        .into_any_element()
    }
    #[cfg(not(feature = "desktop"))]
    {
        let _ = (id, thread, chat);
        view.into_any_element()
    }
}

fn ring(radius: f32, cx: &App) -> AnyElement {
    let gap = space(SpaceStep::Sm, cx);
    div()
        .absolute()
        .inset(px(-gap))
        .border(px(FOCUS_WIDTH))
        .border_color(cx.theme().ring)
        .rounded(px(radius + gap))
        .into_any_element()
}

fn bubble(
    id: u64,
    cards: Option<AnyElement>,
    wording: Option<AnyElement>,
    files: Option<AnyElement>,
    hover: Hover,
    available: Option<f32>,
    cx: &mut App,
) -> AnyElement {
    let place = hover.place;
    let focused = hover.focused;
    let hover = hover_actions(id, hover, cx);
    let radius = crate::theme::radius(cx);
    let bubble = div()
        .id(ids::named("message-bubble", id))
        .relative()
        .bg(cx.theme().secondary)
        .rounded(px(radius))
        .px(px(space(SpaceStep::Md, cx)))
        .py(px(space(SpaceStep::Sm, cx)))
        .child(
            v_flex()
                .gap(px(space(SpaceStep::Sm, cx)))
                .items_start()
                .children(cards)
                .when_some(wording, gpui::ParentElement::child)
                .children(files),
        )
        .ui_container();
    let max = px(available.map_or(composer::COLUMN, |width| width.min(composer::COLUMN)) * 0.8);
    let body = match place {
        Chip::Margin => h_flex()
            .relative()
            .items_end()
            .child(hover)
            .child(div().max_w(max).child(bubble))
            .when(focused, |row| row.child(ring(radius, cx))),
        Chip::Overlay => div()
            .relative()
            .max_w(max)
            .child(bubble)
            .child(hover)
            .when(focused, |row| row.child(ring(radius, cx))),
    };
    v_flex().items_end().child(body).into_any_element()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Chip {
    Margin,
    Overlay,
}

impl Chip {
    fn of(available: Option<f32>, ending: prose::Ending) -> Self {
        match available {
            Some(width)
                if width + 2. * crate::design::geometry::chat::TRANSCRIPT_ROW_INSET
                    >= composer::COLUMN
                    && ending == prose::Ending::Words =>
            {
                Self::Margin
            }
            _ => Self::Overlay,
        }
    }
}

struct Hover {
    clock: SharedString,
    text: SharedString,
    place: Chip,
    user: bool,
    focused: bool,
    menu: Menu,
}

fn hover_actions(id: u64, hover: Hover, cx: &mut App) -> AnyElement {
    let Hover {
        clock,
        text,
        place,
        user,
        focused,
        menu,
    } = hover;
    let surface = if user {
        cx.theme().secondary
    } else {
        cx.theme().background
    };
    let gap = px(space(SpaceStep::Sm, cx));
    let mut chip = h_flex()
        .id(format!("chat-message-chip-{id}"))
        .gap(gap)
        .items_center()
        .rounded(px(crate::theme::radius(cx)));
    chip = match (place, user) {
        (Chip::Margin, true) => chip.pr(gap),
        (Chip::Margin, false) => chip.absolute().bottom_0().right_0(),
        (Chip::Overlay, _) => chip.absolute().bottom_0().right_0().pl(gap).bg(surface),
    };
    if place == Chip::Overlay {
        chip = chip.child(fade(id, surface, cx));
    }
    let edit_button = menu.edit.then(|| {
        let chat = menu.chat.clone();
        let seq = menu.seq;
        control(
            format!("chat-edit-{id}"),
            Facts::button("Edit and rerun"),
            IconButton::new(
                format!("chat-edit-{id}-button"),
                kg_kit::icons::IconName::Pencil,
                "Edit and rerun",
            )
            .tooltip("Edit and rerun…")
            .skip_tab()
            .on_click(move |_, window, cx| {
                _ = chat.update(cx, |this, cx| this.start_sent_here(seq, window, cx));
            }),
        )
    });
    let fork_button = menu.cont.then(|| {
        let chat = menu.chat.clone();
        let seq = menu.seq;
        control(
            format!("chat-fork-{id}"),
            Facts::button("Continue in a new thread"),
            IconButton::new(
                format!("chat-fork-{id}-button"),
                kg_kit::icons::IconName::GitBranch,
                "Continue in a new thread",
            )
            .tooltip("Continue in a new thread")
            .skip_tab()
            .on_click(move |_, window, cx| {
                _ = chat.update(cx, |this, cx| this.continue_from(seq, window, cx));
            }),
        )
    });
    chip.when(!focused, gpui::Styled::invisible)
        .group_hover("chat-message", gpui::Styled::visible)
        .child(
            div()
                .type_caption(cx)
                .text_color(cx.theme().muted_foreground)
                .child(clock),
        )
        .children(edit_button)
        .children(fork_button)
        .child(control(
            format!("chat-copy-{id}"),
            Facts::button("Copy"),
            IconButton::new(
                format!("chat-copy-{id}-button"),
                kg_kit::icons::IconName::Copy,
                "Copy",
            )
            .tooltip("Copy the message")
            .skip_tab()
            .on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
            }),
        ))
        .ui_container()
        .into_any_element()
}

fn fade(id: u64, surface: gpui::Hsla, cx: &App) -> AnyElement {
    let width = px(space(SpaceStep::Lg, cx));
    div()
        .id(format!("chat-copy-fade-{id}"))
        .ui_container()
        .absolute()
        .left(px(-space(SpaceStep::Lg, cx)))
        .top_0()
        .bottom_0()
        .w(width)
        .bg(gpui::linear_gradient(
            90.,
            gpui::linear_color_stop(surface.opacity(0.), 0.),
            gpui::linear_color_stop(surface, 1.),
        ))
        .into_any_element()
}

pub(super) fn notice_view(id: u64, text: &str, cx: &mut App) -> AnyElement {
    div()
        .id(ids::named("notice", id))
        .ui_observe_as(Facts::label(text.to_owned(), text.to_owned()))
        .type_caption(cx)
        .text_color(quiet_ink(cx))
        .child(
            SelectableText::new(
                gpui::ElementId::Name(format!("chat-notice-text-{id}").into()),
                text.to_owned(),
            )
            .document_order(ids::order(id, 0, 0)),
        )
        .into_any_element()
}

pub(super) fn clock(at: Timestamp) -> SharedString {
    jiff::Timestamp::from_millisecond(at.0).map_or_else(
        |_| SharedString::default(),
        |time| {
            SharedString::from(
                time.to_zoned_datetime(jiff::tz::TimeZone::system())
                    .strftime("%H:%M")
                    .to_string(),
            )
        },
    )
}
