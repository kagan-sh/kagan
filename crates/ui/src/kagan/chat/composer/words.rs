use crate::design::{SpaceStep, geometry::composer as geo, space};
use crate::kagan::chat::view::ChatView;
use crate::theme::TypeScale as _;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;
use gpui::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use kg_core::Workspace;
use kg_domain::ThreadStatus;
use kg_kit::component::ActiveTheme as _;
use kg_kit::component::tooltip::Tooltip;
use kg_kit::component::{Icon, Sizable as _, h_flex};
use kg_kit::icons::IconName;

pub(in crate::kagan::chat) fn empty_text(view: &ChatView, cx: &App) -> String {
    let who = view.who(cx);
    if matches!(view.thread_state(cx), Some((ThreadStatus::Starting, _))) {
        return format!("Starting {who}…");
    }
    view.place(cx).map_or_else(
        || format!("{who} is ready."),
        |(folder, _)| format!("{who} is ready in {folder}."),
    )
}

pub(super) fn end_line(view: &ChatView, cx: &App) -> String {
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

pub(super) fn context_row(
    view: &mut ChatView,
    window: &mut Window,
    cx: &mut Context<ChatView>,
) -> Option<AnyElement> {
    let branch = view.place(cx).and_then(|(_, branch)| branch);
    let usage = view.transcript.usage;
    let project = crate::kagan::chat::project::chip(view, window, cx);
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
