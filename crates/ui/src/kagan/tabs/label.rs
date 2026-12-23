use crate::kagan::Kagan;
use crate::kagan::controls::control;
use crate::kagan::right::state::ActivatePanelHeader;
use crate::theme::{FOCUS_WIDTH, SpaceStep, TypeScale as _, radius, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, Context, FocusHandle, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    div, px,
};
use kg_kit::component::{ActiveTheme as _, IconName, h_flex};

pub(in crate::kagan) type CloseTab = (
    SharedString,
    Box<dyn Fn(&mut Kagan, &mut Window, &mut Context<Kagan>)>,
);

#[derive(Clone)]
pub(in crate::kagan) struct TabLabel {
    title: SharedString,
    count: Option<usize>,
}

impl TabLabel {
    pub(in crate::kagan) fn counted(title: impl Into<SharedString>, count: usize) -> Self {
        Self {
            title: title.into(),
            count: Some(count),
        }
    }
}

impl From<SharedString> for TabLabel {
    fn from(title: SharedString) -> Self {
        Self { title, count: None }
    }
}

impl From<&str> for TabLabel {
    fn from(title: &str) -> Self {
        Self {
            title: title.into(),
            count: None,
        }
    }
}

impl From<String> for TabLabel {
    fn from(title: String) -> Self {
        Self {
            title: title.into(),
            count: None,
        }
    }
}

pub(in crate::kagan) fn tab(
    id: impl Into<SharedString>,
    label: impl Into<TabLabel>,
    selected: bool,
    on_select: impl Fn(&mut Kagan, &mut Window, &mut Context<Kagan>) + Clone + 'static,
    close: Option<CloseTab>,
    focus: Option<FocusHandle>,
    cx: &mut Context<Kagan>,
) -> AnyElement {
    let id: SharedString = id.into();
    let TabLabel { title, count } = label.into();
    let select = on_select.clone();
    let (ink, muted) = (cx.theme().foreground, cx.theme().muted_foreground);
    let hover = cx.theme().list_hover;
    let needs = crate::theme::Tone::Needs.color(cx);
    let mono = cx.theme().mono_font_family.clone();
    let name: SharedString = match count {
        Some(count) => format!("{title}, {count} waiting").into(),
        None => title.clone(),
    };
    let close = close.map(|(close_id, close)| {
        let name = format!("Close {title}");
        control(
            close_id.clone(),
            Facts::button(name.clone()),
            crate::design::IconButton::new(format!("{close_id}-button"), IconName::Close, name)
                .tooltip(format!("Close {title}"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    close(this, window, cx);
                })),
        )
    });
    let face = h_flex()
        .id(SharedString::from(format!("{id}-face")))
        .ui_container()
        .items_center()
        .gap(px(space(SpaceStep::Xs, cx)))
        .h(px(crate::theme::row_height(cx)))
        .pl(px(crate::design::geometry::shell::RIGHT_TAB_INSET))
        .pr(px(crate::design::geometry::shell::RIGHT_TAB_INSET))
        .rounded(px(radius(cx)))
        .when(selected, |face| face.bg(cx.theme().secondary))
        .when(!selected, move |face| {
            face.hover(move |face| face.bg(hover))
        })
        .child(
            div()
                .type_body(cx)
                .font_weight(if selected {
                    FontWeight::MEDIUM
                } else {
                    FontWeight::NORMAL
                })
                .text_color(if selected { ink } else { muted })
                .child(title.clone()),
        )
        .children(count.map(|count| {
            div()
                .id(SharedString::from(format!("{id}-count")))
                .ui_observe_as(Facts::label("Waiting", count.to_string()))
                .type_caption(cx)
                .font_family(mono.clone())
                .text_color(needs)
                .child(count.to_string())
        }))
        .children(close)
        .on_click(cx.listener(move |this, _, window, cx| on_select(this, window, cx)));
    let tab = h_flex()
        .flex_none()
        .items_center()
        .rounded(px(radius(cx)))
        .type_caption(cx)
        .child(control(
            id,
            Facts {
                role: Role::Tab,
                selected: Some(selected),
                focus: focus.clone(),
                ..Facts::button(name)
            },
            face,
        ));
    match focus {
        None => tab.into_any_element(),
        Some(focus) => tab
            .track_focus(&focus)
            .tab_stop(true)
            .key_context("PanelHeader")
            .border(px(FOCUS_WIDTH))
            .border_color(cx.theme().transparent)
            .focus_visible(|tab| tab.border_color(cx.theme().ring))
            .on_action(
                cx.listener(move |this, _: &ActivatePanelHeader, window, cx| {
                    select(this, window, cx);
                }),
            )
            .into_any_element(),
    }
}
