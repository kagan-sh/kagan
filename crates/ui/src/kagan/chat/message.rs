use gpui_kit::assets::IconName;
use gpui_kit::base::SelectableText;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClipboardItem, ElementId, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, WeakEntity,
    Window, div, px, relative,
};
use kg_domain::{Attachment, MentionOf, Role, ThreadId, Timestamp};

use super::ChatView;
use super::{composer, work};
use crate::design::geometry::chat::FILE_CHIP_MAX;
use crate::design::{IconButton, SpaceStep, prose, space};
use crate::kagan::controls::{MenuKey, bound_strokes, control, menu_item_with_keys};
use crate::kagan::{ContinueInNewThread, EditMessage};
use crate::theme::FOCUS_WIDTH;
use crate::theme::{TypeScale as _, quiet_ink};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

// What a message row carries: its own content, and the time and author its accessible name uses.
#[derive(Clone, Copy)]
pub(super) struct Said<'a> {
    pub(super) id: u64,
    pub(super) role: Role,
    pub(super) text: &'a str,
    pub(super) attachments: &'a [Attachment],
    pub(super) at: Timestamp,
    pub(super) who: &'a str,
    pub(super) thread: &'a ThreadId,
    pub(super) ending: prose::Ending,
}

#[derive(Clone)]
pub(super) struct Menu {
    chat: WeakEntity<ChatView>,
    seq: u64,
    text: String,
    edit: bool,
    cont: bool,
}

impl Menu {
    pub(super) fn of(
        this: &ChatView,
        chat: &WeakEntity<ChatView>,
        seq: u64,
        role: Role,
        cx: &App,
    ) -> Self {
        let text = this
            .transcript
            .rows
            .iter()
            .find_map(|row| match &row.kind {
                super::part::RowKind::Message { text, .. } if row.id == seq => Some(text.clone()),
                _ => None,
            })
            .unwrap_or_default();
        Self {
            chat: chat.clone(),
            seq,
            text,
            edit: this.can_edit(seq, role, cx),
            cont: role == Role::Agent && this.can_continue_here(seq, cx),
        }
    }

    pub(super) fn none(chat: WeakEntity<ChatView>, seq: u64, _role: Role, text: String) -> Self {
        Self {
            chat,
            seq,
            text,
            edit: false,
            cont: false,
        }
    }

    fn build(self, menu: PopupMenu, _window: &mut Window, cx: &mut App) -> PopupMenu {
        let height = crate::theme::row_height(cx);
        let gap = space(SpaceStep::Lg, cx);
        let copy_id = format!("chat-message-{}-copy", self.seq);
        let copied = self.text.clone();
        let menu = menu.item(
            PopupMenuItem::element(move |_, _| {
                div()
                    .id(copy_id.clone())
                    .ui_observe_as(Facts {
                        role: gpui_kit::Role::MenuItem,
                        ..Facts::button("Copy")
                    })
                    .child("Copy")
            })
            .on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
            }),
        );
        let menu = if self.edit {
            let id = format!("chat-message-{}-edit", self.seq);
            let chat = self.chat.clone();
            let seq = self.seq;
            let key = MenuKey::new(&bound_strokes(&EditMessage, cx), cx);
            menu.item(
                PopupMenuItem::element(move |_, _| {
                    menu_item_with_keys(id.clone(), "Edit and rerun…", key.clone(), height, gap)
                })
                .on_click(move |_, window, cx| {
                    _ = chat.update(cx, |this, cx| this.start_sent_here(seq, window, cx));
                }),
            )
        } else {
            menu
        };
        if self.cont {
            let id = format!("chat-message-{}-continue", self.seq);
            let chat = self.chat.clone();
            let seq = self.seq;
            let key = MenuKey::new(&bound_strokes(&ContinueInNewThread, cx), cx);
            menu.item(
                PopupMenuItem::element(move |_, _| {
                    menu_item_with_keys(
                        id.clone(),
                        "Continue in a new thread",
                        key.clone(),
                        height,
                        gap,
                    )
                })
                .on_click(move |_, window, cx| {
                    _ = chat.update(cx, |this, cx| this.continue_from(seq, window, cx));
                }),
            )
        } else {
            menu
        }
    }
}

pub(super) fn message_view(
    said: Said<'_>,
    menu: Menu,
    available: Option<f32>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let Said {
        id,
        role,
        text,
        attachments,
        at,
        who,
        ending,
        ..
    } = said;
    let user = role == Role::User;
    let element = work::named("message", id);
    let focus = crate::kagan::tab_stop(window, cx, element.clone());
    let focused = focus.is_focused(window);
    let copied = text.to_owned();
    let wording = words(said, available, focused, cx);
    let files = file_chips(id, attachments, cx);
    let cards = super::attach::sent(
        &attachments
            .iter()
            .filter(|attachment| match attachment {
                Attachment::Image { .. } => true,
                // A file the person attached is a card; a file the prompt named is a chip.
                Attachment::File { uri, .. } => !uri.starts_with("file://"),
                Attachment::Mention { .. } => false,
            })
            .cloned()
            .map(super::attach::Staged::new)
            .collect::<Vec<_>>(),
        cx,
    );
    let hover = hover_actions(
        id,
        Hover {
            at,
            text: text.to_owned(),
            place: Chip::of(available, ending),
            user,
            focused,
        },
        cx,
    );
    let body = if user {
        bubble(id, cards, wording, files, hover, focused, cx)
    } else {
        let bare = wording.is_none() && focused;
        v_flex()
            .gap(px(space(SpaceStep::Xs, cx)))
            .when(bare, |column| {
                column.relative().child(ring(crate::theme::radius(cx), cx))
            })
            .children(cards)
            .when_some(wording, gpui_kit::ParentElement::child)
            .children(files)
            .child(hover)
            .into_any_element()
    };
    div()
        .id(element)
        .relative()
        .group("chat-message")
        .track_focus(&focus)
        .tab_stop(true)
        // Enter or Space on a message the keyboard is on copies it, as its chip's Copy does.
        .on_key_down(move |event: &gpui_kit::KeyDownEvent, _, cx| {
            if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
            }
        })
        .ui_observe_as(Facts {
            focus: Some(focus),
            ..Facts::label(format!("{who}, {}", clock(at)), text.to_owned())
        })
        .child(body)
        .context_menu(move |popup, window, cx| menu.clone().build(popup, window, cx))
        .into_any_element()
}

// The prose keeps a readable measure; a code block or a table takes the whole column. A person's
// bubble is narrower than the measure, so its blocks keep the bubble's own width.
fn words(
    said: Said<'_>,
    available: Option<f32>,
    focused: bool,
    cx: &mut App,
) -> Option<AnyElement> {
    let Said {
        id,
        role,
        text,
        thread,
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
            .id(work::named("message-words", id))
            // The column sizes this box to the bubble's width, never to the paragraph's longest
            // line: a width only the content decides would let a long line paint past the bubble.
            .relative()
            .w_full()
            .min_w_0()
            .when(!user, |words| words.max_w(px(width)))
            .type_body(cx)
            .line_height(relative(prose::LINE_HEIGHT))
            .text_color(cx.theme().foreground)
            .child(words_view(id, text, thread, blocks, cx))
            .when(focused && !user, |words| {
                words.child(ring(crate::theme::radius(cx), cx))
            })
            .ui_container()
            .into_any_element(),
    )
}

// An agent's words can hold a prototype fence; the person's own words stay words.
fn words_view(
    id: u64,
    text: &str,
    thread: &ThreadId,
    blocks: prose::Blocks,
    cx: &App,
) -> AnyElement {
    let view = prose::view(
        format!("chat-message-md-{id}"),
        text.to_owned(),
        super::order(id, 0, 0),
        blocks,
        cx,
    );
    let column = match blocks {
        // A person's words are a bubble's text, not a reply that can hold a page.
        prose::Blocks::Box => return view.into_any_element(),
        prose::Blocks::Column(width) => width,
    };
    let thread = thread.clone();
    view.markdown_block_parser(move |node, parse| super::prototype::claim(node, parse, &thread, id))
        .markdown_block_renderer(super::prototype::NAME, move |node, window, cx| {
            // A frame is a block, so it keeps the transcript's column while the prose holds its
            // own measure.
            div()
                .w(px(column))
                .child(super::prototype::draw(node, window, cx))
        })
        .into_any_element()
}

// The keyboard's ring, drawn outside the box on a four-point gap, so focusing a message neither
// re-wraps its words nor touches them. It hugs whatever the row draws: the bubble, the prose, or
// the body.
fn ring(radius: f32, cx: &App) -> AnyElement {
    let gap = space(SpaceStep::Xs, cx);
    div()
        .absolute()
        .inset(px(-gap))
        .border(px(FOCUS_WIDTH))
        .border_color(cx.theme().ring)
        .rounded(px(radius + gap))
        .into_any_element()
}

// A person's message: a bubble on the right at most 80% of the column, with the chip in the free
// space at its left when the column is whole.
fn bubble(
    id: u64,
    cards: Option<AnyElement>,
    wording: Option<AnyElement>,
    files: Option<AnyElement>,
    hover: AnyElement,
    focused: bool,
    cx: &App,
) -> AnyElement {
    let radius = crate::theme::radius(cx);
    let bubble = div()
        .id(work::named("message-bubble", id))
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
                .when_some(wording, gpui_kit::ParentElement::child)
                .children(files),
        )
        .when(focused, |bubble| bubble.child(ring(radius, cx)))
        .ui_container();
    v_flex()
        .items_end()
        .child(
            div()
                .relative()
                .max_w(relative(0.8))
                .child(bubble)
                .child(hover),
        )
        .into_any_element()
}

// Where the time and Copy sit: in the free space beside the prose once the transcript's column
// is whole, else over the words' own end.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Chip {
    Margin,
    Overlay,
}

impl Chip {
    // The column is 760 wide and the prose 640, so everything below the full column has no room;
    // a last block that takes the column leaves none either, because it fills the margin.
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

// The time and Copy that sit at a message's end, so they take no height: a message keeps the
// transcript's 8 pt gap under it, and showing them on hover or focus moves nothing. The message
// is its own Tab stop, and the chip reads that focus rather than tracking the handle a second
// time: two elements on one handle stall the Tab chain.
struct Hover {
    at: Timestamp,
    text: String,
    place: Chip,
    user: bool,
    focused: bool,
}

fn hover_actions(id: u64, hover: Hover, cx: &mut App) -> AnyElement {
    let Hover {
        at,
        text,
        place,
        user,
        focused,
    } = hover;
    let surface = if user {
        cx.theme().secondary
    } else {
        cx.theme().background
    };
    let gap = px(space(SpaceStep::Sm, cx));
    let mut chip = h_flex()
        .id(format!("chat-message-chip-{id}"))
        .absolute()
        .bottom_0()
        .gap(gap)
        .items_center()
        .rounded(px(crate::theme::radius(cx)));
    chip = match (place, user) {
        // A person's bubble is right-aligned, so its free space is at its left.
        (Chip::Margin, true) => chip.right(relative(1.)).pr(gap),
        (Chip::Margin, false) => chip.right_0(),
        (Chip::Overlay, _) => chip.right_0().pl(gap).bg(surface),
    };
    if place == Chip::Overlay {
        chip = chip.child(fade(id, surface, cx));
    }
    chip.when(!focused, gpui_kit::Styled::invisible)
        .group_hover("chat-message", gpui_kit::Styled::visible)
        .child(
            div()
                .type_caption(cx)
                .text_color(cx.theme().muted_foreground)
                .child(clock(at)),
        )
        .child(control(
            format!("chat-copy-{id}"),
            Facts::button("Copy"),
            IconButton::new(
                format!("chat-copy-{id}-button"),
                gpui_kit::assets::IconName::Copy,
                "Copy",
            )
            .tooltip("Copy the message")
            // The message is the one Tab stop here: Enter or Space on it copies, and this
            // button hides itself the moment the message loses the keyboard.
            .skip_tab()
            .on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
            }),
        ))
        .into_any_element()
}

// The pill's left edge dissolves into the words under it, so a full line does not end on a cut.
fn fade(id: u64, surface: gpui_kit::Hsla, cx: &App) -> AnyElement {
    let width = px(space(SpaceStep::Lg, cx));
    div()
        .id(format!("chat-copy-fade-{id}"))
        .ui_container()
        .absolute()
        .left(px(-space(SpaceStep::Lg, cx)))
        .top_0()
        .bottom_0()
        .w(width)
        .bg(gpui_kit::linear_gradient(
            90.,
            gpui_kit::linear_color_stop(surface.opacity(0.), 0.),
            gpui_kit::linear_color_stop(surface, 1.),
        ))
        .into_any_element()
}

// The files and things a message carries, each a chip with its own name and mark: the person can
// see what went with the words without opening the agent's view of them.
pub(super) fn file_chips(id: u64, attachments: &[Attachment], cx: &App) -> Option<AnyElement> {
    let files: Vec<AnyElement> = attachments
        .iter()
        .enumerate()
        .filter_map(|(index, attachment)| match attachment {
            Attachment::File { name, uri, .. } if uri.starts_with("file://") => {
                Some(chip(index, id, name, "File", IconName::FileText, cx))
            }
            Attachment::Mention { of, name, .. } => {
                let (kind, icon) = match of {
                    MentionOf::Folder => ("Folder", IconName::Folder),
                    MentionOf::Thread => ("Thread", IconName::MessagesSquare),
                    MentionOf::Project => ("Project", IconName::Boxes),
                };
                Some(chip(index, id, name, kind, icon, cx))
            }
            Attachment::Image { .. } | Attachment::File { .. } => None,
        })
        .collect();
    (!files.is_empty()).then(|| {
        h_flex()
            .gap(px(space(SpaceStep::Xs, cx)))
            .flex_wrap()
            .min_w_0()
            .children(files)
            .into_any_element()
    })
}

fn chip(index: usize, id: u64, name: &str, kind: &str, icon: IconName, cx: &App) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let tip = name.to_owned();
    let label = format!("{kind} {name}");
    div()
        .id(ElementId::Name(format!("chat-file-{id}-{index}").into()))
        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        .ui_observe_as(Facts::label(label, name.to_owned()))
        .flex()
        .items_center()
        .gap(px(space(SpaceStep::Xs, cx)))
        .min_w_0()
        .max_w(px(FILE_CHIP_MAX))
        .px(px(space(SpaceStep::Sm, cx)))
        .h(px(crate::theme::control_height(cx)))
        .rounded(px(crate::theme::radius(cx)))
        .bg(cx.theme().background)
        .child(Icon::new(icon).xsmall().text_color(muted))
        .child(
            div()
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .type_caption(cx)
                .child(name.to_owned()),
        )
        .into_any_element()
}

pub(super) fn notice_view(id: u64, text: &str, cx: &mut App) -> AnyElement {
    div()
        .id(work::named("notice", id))
        .ui_observe_as(Facts::label(text.to_owned(), text.to_owned()))
        .type_caption(cx)
        .text_color(quiet_ink(cx))
        .child(
            SelectableText::new(
                gpui_kit::ElementId::Name(format!("chat-notice-text-{id}").into()),
                text.to_owned(),
            )
            .document_order(super::order(id, 0, 0)),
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
