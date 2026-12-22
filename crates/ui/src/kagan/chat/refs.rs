use gpui::{
    AnyElement, App, Context, ElementId, Focusable as _, InteractiveElement as _, IntoElement,
    ParentElement as _, Styled as _, Window, div, px,
};
use kg_kit::component::ActiveTheme as _;
use kg_kit::component::{Icon, Sizable as _, h_flex};
use kg_kit::icons::IconName;

use crate::design::{IconButton, SpaceStep, control_height, space};
use crate::kagan::chat::view::ChatView;
use crate::kagan::controls::{control, reported};
use crate::theme::TypeScale as _;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;
use kg_domain::ThreadId;

pub(super) fn parse_thread_ref(raw: &str) -> Option<ThreadId> {
    let text = raw.trim().trim_matches(['"', '\'']);
    let id = text
        .strip_prefix("@thread:")
        .or_else(|| text.strip_prefix("thread:"))
        .unwrap_or(text);
    let id = id.trim_end_matches([',', '.', ';', ':', ')', ']', '}', '"', '\'']);
    if !id.starts_with("thr_") {
        return None;
    }
    let candidate = ThreadId(id.to_owned());
    candidate.plain().then_some(candidate)
}

pub(super) fn title_of(id: &ThreadId, cx: &App) -> String {
    resolve(id, cx).map_or_else(|| id.0.clone(), |(title, _)| title)
}

pub(super) fn exists(id: &ThreadId, cx: &App) -> bool {
    resolve(id, cx).is_some()
}

pub(super) fn resolve(id: &ThreadId, cx: &App) -> Option<(String, bool)> {
    let workspace = kg_core::Workspace::global(cx);
    let workspace = workspace.read(cx);
    if let Some(thread) = workspace
        .sidebar(cx)
        .threads
        .iter()
        .find(|thread| thread.id == *id)
    {
        return Some((thread.title.clone(), thread.archived_at.is_some()));
    }
    workspace.thread(id).map(|thread| {
        let record = thread.read(cx).record();
        (record.title.clone(), record.archived_at.is_some())
    })
}

pub(super) fn row(
    refs: &[ThreadId],
    window: &mut Window,
    cx: &mut Context<ChatView>,
) -> Option<AnyElement> {
    if refs.is_empty() {
        return None;
    }
    let mut list = div()
        .id("chat-thread-refs")
        .ui_container()
        .w_full()
        .flex()
        .flex_wrap()
        .gap(px(space(SpaceStep::Xs, cx)))
        .pb(px(space(SpaceStep::Xs, cx)));
    for (index, id) in refs.iter().enumerate() {
        list = list.child(pill(id, index, window, cx));
    }
    Some(list.into_any_element())
}

fn pill(
    id: &ThreadId,
    index: usize,
    window: &mut Window,
    cx: &mut Context<ChatView>,
) -> AnyElement {
    let title = title_of(id, cx);
    let remove_tip = format!("Remove thread reference {title}");
    let remove_focus =
        crate::design::tab_stop(window, cx, format!("chat-thread-ref-{index}-remove-focus"));
    let chrome = h_flex()
        .id(ElementId::Name(
            format!("chat-thread-ref-{index}-chip").into(),
        ))
        .h(px(control_height(cx)))
        .px(px(space(SpaceStep::Sm, cx)))
        .gap(px(space(SpaceStep::Xs, cx)))
        .items_center()
        .rounded(px(crate::theme::radius(cx)))
        .bg(cx.theme().background)
        .child(
            Icon::new(IconName::MessagesSquare)
                .xsmall()
                .text_color(cx.theme().muted_foreground),
        )
        .child(
            div()
                .min_w_0()
                .max_w(px(crate::design::geometry::chat::FILE_CHIP_MAX))
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .type_caption(cx)
                .child(title.clone()),
        )
        .child(control(
            ElementId::Name(format!("chat-thread-ref-{index}-remove-button").into()),
            Facts {
                focus: Some(remove_focus.clone()),
                ..Facts::button(remove_tip.clone())
            },
            IconButton::new(
                format!("chat-thread-ref-{index}-remove-icon"),
                IconName::X,
                remove_tip.clone(),
            )
            .tooltip(remove_tip)
            .focus(&remove_focus)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.remove_thread_ref(index, window, cx);
            })),
        ));
    reported(
        format!("chat-thread-ref-{index}"),
        Facts {
            ..Facts::label(format!("Thread {title}"), title)
        },
        chrome,
    )
    .into_any_element()
}

impl ChatView {
    pub(super) fn mention_attachments(&self, cx: &App) -> Vec<kg_domain::Attachment> {
        self.thread_refs
            .iter()
            .map(|id| kg_domain::Attachment::Mention {
                of: kg_domain::MentionOf::Thread,
                name: title_of(id, cx),
                uri: format!("kg://thread/{}", id.0),
            })
            .collect()
    }

    pub(super) fn push_thread_ref(&mut self, id: kg_domain::ThreadId, cx: &mut Context<Self>) {
        if self.thread_refs.contains(&id) {
            return;
        }
        self.thread_refs.push(id);
        self.save_composer(cx);
        cx.notify();
    }

    pub(super) fn remove_thread_ref(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if index < self.thread_refs.len() {
            self.thread_refs.remove(index);
            self.save_composer(cx);
            self.after_ref_removed(window, cx);
            cx.notify();
        }
    }

    pub(super) fn save_composer(&mut self, cx: &mut Context<Self>) {
        let text = self.prompt.read(cx).value().to_string();
        super::draft::keep_all(
            &self.thread,
            text,
            self.attachments(),
            self.thread_refs.clone(),
            self.handoff.clone(),
            cx,
        );
    }

    pub(super) fn pop_ref_at_caret(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.thread_refs.is_empty() {
            return false;
        }
        let prompt = self.prompt.read(cx);
        if !prompt.focus_handle(cx).is_focused(window) {
            return false;
        }
        if prompt.selected_range() != (0..0) {
            return false;
        }
        self.thread_refs.pop();
        self.save_composer(cx);
        self.after_ref_removed(window, cx);
        cx.notify();
        true
    }
}
