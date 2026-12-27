use std::any::Any;

use gpui::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    Styled as _, div, px,
};
use kg_kit::base::text::{MarkdownNode, markdown_ast};
use kg_kit::component::ActiveTheme as _;

use crate::theme::{SpaceStep, fixed, radius, space, type_mono};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

pub(super) fn closed(fence: &str) -> bool {
    let Some(marker) = fence.trim_start().chars().next() else {
        return false;
    };
    if !matches!(marker, '`' | '~') {
        return false;
    }
    fence
        .lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .is_some_and(|line| {
            let line = line.trim();
            line.len() >= 3 && line.chars().all(|c| c == marker)
        })
}

pub(super) fn claim<T>(
    name: &'static str,
    label: &str,
    node: &markdown_ast::Node,
    source: &str,
    base: usize,
    matches: impl FnOnce(&str) -> bool,
    data: impl FnOnce(usize, usize, Option<String>) -> T,
) -> Option<MarkdownNode>
where
    T: Any + Send + Sync + 'static,
{
    let markdown_ast::Node::Code(code) = node else {
        return None;
    };
    if !code.lang.as_deref().is_some_and(matches)
        || code
            .meta
            .as_deref()
            .is_some_and(|meta| !meta.trim().is_empty())
    {
        return None;
    }
    let position = node.position()?;
    let fence = source.get(position.start.offset..position.end.offset)?;
    if !closed(fence) {
        return None;
    }
    let bytes = code.value.len();
    let body = (bytes <= fixed::PROTOTYPE_BYTES).then(|| code.value.clone());
    Some(
        MarkdownNode::new(name, data(base + position.start.offset, bytes, body))
            .text(code.value.clone())
            .markdown(fence)
            .accessibility_label(label),
    )
}

pub(super) fn source_block(id: ElementId, label: &'static str, text: &str, cx: &App) -> AnyElement {
    div()
        .id(id)
        .ui_observe_as(Facts {
            role: Role::Label,
            ..Facts::button(label)
        })
        .w_full()
        .min_w_0()
        .p(px(space(SpaceStep::Sm, cx)))
        .rounded(px(radius(cx)))
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().secondary)
        .font_family(cx.theme().mono_font_family.clone())
        .text_size(px(type_mono(cx)))
        .child(text.to_owned())
        .into_any_element()
}
