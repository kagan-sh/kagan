use crate::kagan::chat::ids;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, ClipboardItem, ElementId, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, WeakEntity,
    Window, div, px, relative,
};
use kg_domain::{Attachment, MentionOf, Role, ThreadId, Timestamp};
use kg_kit::base::SelectableText;
use kg_kit::component::ActiveTheme as _;
use kg_kit::component::menu::{ContextMenuExt as _, PopupMenu, PopupMenuItem};
use kg_kit::component::tooltip::Tooltip;
use kg_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use kg_kit::icons::IconName;

use super::composer;
use crate::design::geometry::chat::FILE_CHIP_MAX;
use crate::design::{IconButton, SpaceStep, prose, space};
use crate::kagan::actions::{ContinueInNewThread, EditMessage};
use crate::kagan::chat::part::model::Staged;
use crate::kagan::chat::view::ChatView;
use crate::kagan::controls::{MenuKey, bound_strokes, control, menu_item_with_keys};
use crate::theme::{FOCUS_WIDTH, TypeScale as _, quiet_ink};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

// What a message row carries: its own content, and the time and author its accessible name uses.
#[derive(Clone, Copy)]
pub(super) struct Said<'a> {
    pub(super) id: u64,
    pub(super) role: Role,
    pub(super) text: &'a SharedString,
    pub(super) staged: &'a [Staged],
    pub(super) at: Timestamp,
    pub(super) who: &'a str,
    pub(super) thread: &'a ThreadId,
    pub(super) ending: prose::Ending,
    pub(super) kagan: &'a WeakEntity<crate::kagan::Kagan>,
}

#[derive(Clone)]
pub(super) struct Menu {
    chat: WeakEntity<ChatView>,
    seq: u64,
    text: SharedString,
    edit: bool,
    cont: bool,
}

impl Menu {
    pub(super) fn of(
        this: &ChatView,
        chat: &WeakEntity<ChatView>,
        seq: u64,
        role: Role,
        text: SharedString,
        cx: &App,
    ) -> Self {
        Self {
            chat: chat.clone(),
            seq,
            text,
            edit: this.can_edit(seq, role, cx),
            cont: role == Role::Agent && this.can_continue_here(seq, cx),
        }
    }

    pub(super) fn none(chat: WeakEntity<ChatView>, seq: u64, text: SharedString) -> Self {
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
        let copy_key = MenuKey::new(&[], cx);
        let copied = self.text.clone();
        let menu = menu.item(
            PopupMenuItem::element(move |_, _| {
                menu_item_with_keys(copy_id.clone(), "Copy", copy_key.clone(), height, gap, None)
            })
            .on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(copied.to_string()));
            }),
        );
        let menu = if self.edit {
            let id = format!("chat-message-{}-edit", self.seq);
            let chat = self.chat.clone();
            let seq = self.seq;
            let key = MenuKey::new(&bound_strokes(&EditMessage, cx), cx);
            menu.item(
                PopupMenuItem::element(move |_, _| {
                    menu_item_with_keys(
                        id.clone(),
                        "Edit and rerun…",
                        key.clone(),
                        height,
                        gap,
                        None,
                    )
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
                        None,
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
    focus: FocusHandle,
    available: Option<f32>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let Said {
        id,
        role,
        text,
        staged,
        at,
        who,
        ending,
        ..
    } = said;
    let user = role == Role::User;
    let element = ids::named("message", id);
    let focused = focus.is_focused(window);
    let copied = text.clone();
    let wording = words(said, available, cx);
    let files = file_chips(id, text, staged, said.kagan, window, cx);
    let cards: Vec<&Staged> = staged
        .iter()
        .filter(|item| match &item.attachment {
            Attachment::Image { .. } => true,
            // A file the person attached is a card; a file the prompt named is a chip.
            Attachment::File { uri, .. } => !uri.starts_with("file://"),
            Attachment::Mention { .. } => false,
        })
        .collect();
    let cards = super::attach::sent(&cards, cx);
    let hover = Hover {
        at,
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
        // Enter or Space on a message the keyboard is on copies it, as its chip's Copy does.
        .on_key_down(move |event: &gpui::KeyDownEvent, _, cx| {
            if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                cx.write_to_clipboard(ClipboardItem::new_string(copied.to_string()));
            }
        })
        .ui_observe_as(Facts {
            focus: Some(focus),
            ..Facts::label(format!("{who}, {}", clock(at)), text.clone())
        })
        .child(body)
        .when(focused && !user, |message| {
            message.child(ring(crate::theme::radius(cx), cx))
        })
        .context_menu(move |popup, window, cx| menu.clone().build(popup, window, cx))
        .into_any_element()
}

// The prose keeps a readable measure; a code block or a table takes the whole column. A person's
// bubble is narrower than the measure, so its blocks keep the bubble's own width.
fn words(said: Said<'_>, available: Option<f32>, cx: &mut App) -> Option<AnyElement> {
    let Said {
        id,
        role,
        text,
        thread,
        kagan,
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
            // The column sizes this box to the bubble's width, never to the paragraph's longest
            // line: a width only the content decides would let a long line paint past the bubble.
            .relative()
            .w_full()
            .min_w_0()
            .when(!user, |words| words.max_w(px(width)))
            .type_body(cx)
            .line_height(relative(prose::LINE_HEIGHT))
            .text_color(cx.theme().foreground)
            .child(words_view(id, text, thread, kagan, blocks, cx))
            .ui_container()
            .into_any_element(),
    )
}

// An agent's words can hold a prototype fence; the person's own words stay words.
fn words_view(
    id: u64,
    text: &SharedString,
    thread: &ThreadId,
    kagan: &WeakEntity<crate::kagan::Kagan>,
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
    let view = crate::kagan::browser::links::chat_links(view, kagan);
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

// The keyboard's ring, drawn on an eight-point padding around what the row draws: the whole agent
// message, or a person's bubble and chip. Over the box, so focusing re-wraps nothing.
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

// A person's message: a bubble on the right at most 80% of the column, with the chip in the free
// space at its left when the column is whole; the ring hugs both there, and the bubble in a
// narrow column where the chip overlays its end.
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
    text: SharedString,
    place: Chip,
    user: bool,
    focused: bool,
    menu: Menu,
}

fn hover_actions(id: u64, hover: Hover, cx: &mut App) -> AnyElement {
    let Hover {
        at,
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
        // A person's bubble is right-aligned, so its free space is at its left.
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
                .child(clock(at)),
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
            // The message is the one Tab stop here: Enter or Space on it copies, and this
            // button hides itself the moment the message loses the keyboard.
            .skip_tab()
            .on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
            }),
        ))
        .ui_container()
        .into_any_element()
}

// The pill's left edge dissolves into the words under it, so a full line does not end on a cut.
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

// The files and things a message carries: files as chips, thread references as live pills that
// jump to the thread.
pub(super) fn file_chips(
    id: u64,
    text: &str,
    staged: &[Staged],
    kagan: &WeakEntity<crate::kagan::Kagan>,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    let attachments = || staged.iter().map(|item| &item.attachment);
    let mut seen: Vec<ThreadId> = Vec::new();
    let mut refs: Vec<(ThreadId, String)> = Vec::new();
    for attachment in attachments() {
        if let Attachment::Mention {
            of: MentionOf::Thread,
            name,
            uri,
        } = attachment
            && let Some(thread) = uri.strip_prefix("kg://thread/")
        {
            let tid = ThreadId(thread.to_owned());
            if !seen.contains(&tid) {
                seen.push(tid.clone());
                refs.push((tid, name.clone()));
            }
        }
    }
    for raw in kg_domain::bare_ids(text) {
        let tid = ThreadId(raw);
        if tid.0.len() > 4
            && tid.plain()
            && super::refs::resolve(&tid, cx).is_some()
            && !seen.contains(&tid)
        {
            seen.push(tid.clone());
            refs.push((tid, String::new()));
        }
    }
    let mut files: Vec<AnyElement> = attachments()
        .enumerate()
        .filter_map(|(index, attachment)| match attachment {
            Attachment::File { name, uri, .. } if uri.starts_with("file://") => {
                Some(chip(index, id, name, "File", IconName::FileText, cx))
            }
            Attachment::Mention { of, name, .. } => {
                if *of == MentionOf::Thread {
                    return None;
                }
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
    for (offset, (tid, fallback)) in refs.iter().enumerate() {
        files.push(thread_pill(id, offset, tid, fallback, kagan, window, cx));
    }
    (!files.is_empty()).then(|| {
        h_flex()
            .gap(px(space(SpaceStep::Xs, cx)))
            .flex_wrap()
            .min_w_0()
            .children(files)
            .into_any_element()
    })
}

fn thread_chip_style(chip: gpui::Stateful<gpui::Div>, cx: &App) -> gpui::Stateful<gpui::Div> {
    chip.h(px(crate::theme::control_height(cx)))
        .px(px(space(SpaceStep::Sm, cx)))
        .gap(px(space(SpaceStep::Xs, cx)))
        .rounded(px(crate::theme::radius(cx)))
        .bg(cx.theme().background)
}

fn thread_chip_contents(name: SharedString, cx: &App) -> [AnyElement; 2] {
    let muted = cx.theme().muted_foreground;
    [
        Icon::new(IconName::MessagesSquare)
            .xsmall()
            .text_color(muted)
            .into_any_element(),
        div()
            .min_w_0()
            .overflow_hidden()
            .text_ellipsis()
            .whitespace_nowrap()
            .type_caption(cx)
            .child(name)
            .into_any_element(),
    ]
}

fn thread_pill(
    msg: u64,
    index: usize,
    tid: &ThreadId,
    fallback: &str,
    kagan: &WeakEntity<crate::kagan::Kagan>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let record = super::refs::resolve(tid, cx);
    let Some((title, archived)) = record else {
        let name = if fallback.is_empty() {
            tid.0.clone()
        } else {
            fallback.to_owned()
        };
        return thread_chip_style(
            div()
                .id(ElementId::Name(
                    format!("chat-thread-ref-{msg}-{index}").into(),
                ))
                .flex()
                .items_center(),
            cx,
        )
        .min_w_0()
        .max_w(px(FILE_CHIP_MAX))
        .text_color(cx.theme().muted_foreground)
        .tooltip(move |window, cx| Tooltip::new("Thread deleted".to_owned()).build(window, cx))
        .ui_observe_as(Facts::label("Deleted thread".to_owned(), name.clone()))
        .children(thread_chip_contents(name.into(), cx))
        .into_any_element();
    };
    let tip = if archived {
        format!("{title} (archived) · Open thread")
    } else {
        format!("{title} · Open thread")
    };
    let focus = crate::design::tab_stop(window, cx, format!("chat-thread-ref-{msg}-{index}-focus"));
    let target = tid.clone();
    let go = kagan.clone();
    let open = move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut App| {
        let target = target.clone();
        _ = go.update(cx, |kagan, cx| kagan.select(target, window, cx));
    };
    let key_target = tid.clone();
    let key_go = kagan.clone();
    let key_open = move |event: &gpui::KeyDownEvent, window: &mut Window, cx: &mut App| {
        if matches!(event.keystroke.key.as_str(), "enter" | "space") {
            let target = key_target.clone();
            _ = key_go.update(cx, |kagan, cx| kagan.select(target, window, cx));
            cx.stop_propagation();
        }
    };
    let label = format!("Thread {title}");
    let chip = thread_chip_style(
        crate::kagan::chat::chip::interactive_chip(
            ElementId::Name(format!("chat-thread-ref-{msg}-{index}-chip").into()),
            &focus,
            cx,
        ),
        cx,
    )
    .hover(|row| row.bg(cx.theme().list_hover))
    .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
    .on_click(open)
    .on_key_down(key_open)
    .children(thread_chip_contents(title.clone().into(), cx));
    crate::kagan::controls::control(
        ElementId::Name(format!("chat-thread-ref-{msg}-{index}").into()),
        Facts {
            focus: Some(focus),
            hint: Some("Open thread".into()),
            ..Facts::button(label.clone())
        },
        chip,
    )
    .into_any_element()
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
