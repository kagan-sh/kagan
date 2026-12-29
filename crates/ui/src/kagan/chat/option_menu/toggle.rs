use crate::{
    design::{self, SpaceStep, space},
    kagan::{
        chat::{
            thread_option::{self, Ends},
            view::ChatView,
        },
        controls::reported,
    },
    ui_registry::Facts,
};
use gpui::IntoElement as _;
use gpui::{
    AnyElement, Context, ElementId, InteractiveElement as _, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, WeakEntity, Window, div, px,
};
use kg_domain::ThreadOption;
use kg_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, tooltip::Tooltip};
use kg_ui_shared::chat::chip::interactive_chip;
pub(super) fn toggle_row(
    option: &ThreadOption,
    ends: &Ends<'_>,
    weak: &WeakEntity<ChatView>,
    window: &mut Window,
    cx: &mut Context<ChatView>,
) -> AnyElement {
    let value = thread_option::current(option);
    let (target, live) = if value.value == ends.on.value {
        (ends.off, true)
    } else {
        (ends.on, false)
    };
    let (target_value, option_id) = (target.value.clone(), option.id.clone());
    let focus = crate::design::tab_stop(
        window,
        cx,
        ElementId::Name(format!("chat-toggle-{}-switch", option.id).into()),
    );
    let weak = weak.clone();
    let label = SharedString::from(format!("{}: {}", option.name, value.name));
    let tip = format!(
        "{}. {}",
        thread_option::describe(option, &value),
        if live { "Turn it off." } else { "Turn it on." }
    );
    let muted = cx.theme().muted_foreground;
    let toggle = interactive_chip(
        ElementId::Name(format!("chat-toggle-{}-switch", option.id).into()),
        &focus,
        cx,
    )
    .rounded_full()
    .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
    .on_click(move |event, _, cx| {
        if let Some(action) = crate::kagan::person::PersonAction::from_click(event) {
            thread_option::send(&weak, &option_id, &target_value, action, cx);
        }
    })
    .child(design::popover::switch(
        if live {
            design::popover::Switch::On
        } else {
            design::popover::Switch::Off
        },
        cx,
    ));
    h_flex()
        .id(format!("chat-toggle-row-{}", option.id))
        .min_h(px(design::ROW_ONE_LINE))
        .px(px(space(SpaceStep::Sm, cx)))
        .items_center()
        .gap(px(space(SpaceStep::Sm, cx)))
        .child(
            Icon::new(thread_option::icon(option))
                .xsmall()
                .text_color(muted),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .child(option.name.clone()),
        )
        .child(reported(
            format!("chat-toggle-{}", option.id),
            Facts {
                role: Role::Switch,
                selected: Some(live),
                value: Some(value.name.into()),
                focus: Some(focus),
                ..Facts::button(label)
            },
            toggle,
        ))
        .into_any_element()
}
