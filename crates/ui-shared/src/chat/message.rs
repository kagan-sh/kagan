mod chips;
use super::composer;
use super::host::{ChatHost, MarkdownKind, MarkdownView};
use super::ids;
use super::part::model::Staged;
use crate::design::{IconButton, SpaceStep, prose, space};
use crate::theme::{FOCUS_WIDTH, TypeScale as _, quiet_ink};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;
pub use chips::file_chips;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, ClipboardItem, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, Styled as _, Window, div, px, relative,
};
use kg_domain::{Attachment, Role, ThreadId};
use kg_kit::base::SelectableText;
use kg_kit::component::ActiveTheme as _;
use kg_kit::component::menu::ContextMenuExt as _;
use kg_kit::component::{h_flex, v_flex};
pub(super) struct Said<'a, H: ChatHost> {
    pub(super) id: u64,
    pub(super) role: Role,
    pub(super) text: &'a SharedString,
    pub(super) refs: &'a [ThreadId],
    pub(super) staged: &'a [Staged],
    pub(super) clock: &'a SharedString,
    pub(super) who: &'a str,
    pub(super) ending: prose::Ending,
    pub(super) host: H,
}
pub(super) fn message_view<H: ChatHost>(
    said: Said<'_, H>,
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
        host,
    } = said;
    let user = role == Role::User;
    let element = ids::named("message", id);
    let focused = focus.is_focused(window);
    let copied = text.clone();
    let menu = host.message_menu(id, role, text.clone(), cx);
    let context = menu.context.clone();
    let wording = words(id, role, text, &host, available, cx);
    let files = file_chips(id, refs, staged, &host, window, cx);
    let cards: Vec<&Staged> = staged
        .iter()
        .filter(|item| match &item.attachment {
            Attachment::Image { .. } => true,
            Attachment::File { uri, .. } => !uri.starts_with("file://"),
            Attachment::Mention { .. } => false,
        })
        .collect();
    let cards = host.sent_cards(&cards, cx);
    let hover = Hover {
        clock: clock.clone(),
        text: text.clone(),
        place: Chip::of(available, ending),
        role,
        focused,
        edit: menu.edit,
        cont: menu.cont,
        seq: id,
        host,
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
        .context_menu(move |popup, window, cx| context(popup, window, cx))
        .into_any_element()
}
fn words<H: ChatHost>(
    id: u64,
    role: Role,
    text: &SharedString,
    host: &H,
    available: Option<f32>,
    cx: &mut App,
) -> Option<AnyElement> {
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
            .child(host.markdown_view(
                MarkdownView {
                    id: format!("chat-message-md-{id}"),
                    text: text.clone(),
                    row: id,
                    order: ids::order(id, 0, 0),
                    blocks,
                    kind: MarkdownKind::Message,
                },
                cx,
            ))
            .ui_container()
            .into_any_element(),
    )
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
fn bubble<H: ChatHost>(
    id: u64,
    cards: Option<AnyElement>,
    wording: Option<AnyElement>,
    files: Option<AnyElement>,
    hover: Hover<H>,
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
struct Hover<H: ChatHost> {
    clock: SharedString,
    text: SharedString,
    place: Chip,
    role: Role,
    focused: bool,
    edit: bool,
    cont: bool,
    seq: u64,
    host: H,
}
fn hover_actions<H: ChatHost>(id: u64, hover: Hover<H>, cx: &mut App) -> AnyElement {
    let Hover {
        clock,
        text,
        place,
        role,
        focused,
        edit,
        cont,
        seq,
        host,
    } = hover;
    let user = role == Role::User;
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
    let edit_button = edit.then(|| {
        let host = host.clone();
        div()
            .id(format!("chat-edit-{id}"))
            .ui_observe_as(Facts::button("Edit and rerun"))
            .child(
                IconButton::new(
                    format!("chat-edit-{id}-button"),
                    kg_kit::icons::IconName::Pencil,
                    "Edit and rerun",
                )
                .tooltip("Edit and rerun…")
                .skip_tab()
                .on_click(move |_, window, cx| {
                    host.edit_message(seq, window, cx);
                }),
            )
    });
    let fork_button = cont.then(|| {
        let host = host.clone();
        div()
            .id(format!("chat-fork-{id}"))
            .ui_observe_as(Facts::button("Continue in a new thread"))
            .child(
                IconButton::new(
                    format!("chat-fork-{id}-button"),
                    kg_kit::icons::IconName::GitBranch,
                    "Continue in a new thread",
                )
                .tooltip("Continue in a new thread")
                .skip_tab()
                .on_click(move |_, window, cx| {
                    host.continue_message(seq, window, cx);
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
        .child(
            div()
                .id(format!("chat-copy-{id}"))
                .ui_observe_as(Facts::button("Copy"))
                .child(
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
                ),
        )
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
