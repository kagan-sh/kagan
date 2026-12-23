use crate::design::geometry::chat::FILE_CHIP_MAX;
use crate::design::{SpaceStep, space};
use crate::kagan::chat::part::model::Staged;
use crate::kagan::chat::view::{ChatRequest, ChatView};
use crate::theme::TypeScale as _;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;
use gpui::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, WeakEntity, Window, div, px,
};
use kg_domain::{Attachment, MentionOf, ThreadId};
use kg_kit::component::ActiveTheme as _;
use kg_kit::component::tooltip::Tooltip;
use kg_kit::component::{Icon, Sizable as _, h_flex};
use kg_kit::icons::IconName;
use std::rc::Rc;

pub(in crate::kagan::chat) fn file_chips(
    id: u64,
    text: &str,
    staged: &[Staged],
    chat: &WeakEntity<ChatView>,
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
            && crate::kagan::chat::refs::resolve(&tid, cx).is_some()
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
        files.push(thread_pill(id, offset, tid, fallback, chat, window, cx));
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
    chat: &WeakEntity<ChatView>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let record = crate::kagan::chat::refs::resolve(tid, cx);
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
    let go: Rc<dyn Fn(&mut App)> = {
        let (chat, target) = (chat.clone(), tid.clone());
        Rc::new(move |cx| {
            _ = chat.update(cx, |_, cx| cx.emit(ChatRequest::Select(target.clone())));
        })
    };
    let key_go = go.clone();
    let open = move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut App| go(cx);
    let key_open = move |event: &gpui::KeyDownEvent, _: &mut Window, cx: &mut App| {
        if matches!(event.keystroke.key.as_str(), "enter" | "space") {
            key_go(cx);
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

pub(super) fn chip(
    index: usize,
    id: u64,
    name: &str,
    kind: &str,
    icon: IconName,
    cx: &App,
) -> AnyElement {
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
