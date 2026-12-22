use std::collections::BTreeSet;
use std::rc::Rc;

use gpui::{
    AnyElement, App, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, Role, SharedString, StatefulInteractiveElement as _, Styled as _, WeakEntity, Window,
    div, px,
};
use kg_domain::{PlanEntry, PlanStatus, ThreadId};
use kg_kit::component::ActiveTheme as _;
use kg_kit::component::tooltip::Tooltip;
use kg_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use kg_kit::icons::IconName;

use super::body;
use super::kind;
use super::work;
use crate::design::{SpaceStep, space};
use crate::theme::{Tone, TypeScale as _, control_height};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

pub(super) struct Cards {
    open: BTreeSet<&'static str>,
    children: Vec<(ThreadId, SharedString)>,
    plan: Option<(u64, Vec<PlanEntry>)>,
    kagan: WeakEntity<crate::kagan::Kagan>,
}

impl Cards {
    pub(super) fn new(kagan: WeakEntity<crate::kagan::Kagan>) -> Self {
        Self {
            open: BTreeSet::new(),
            children: Vec::new(),
            plan: None,
            kagan,
        }
    }

    pub(super) fn has_cards(&self) -> bool {
        !self.children.is_empty() || self.plan.is_some()
    }

    pub(super) fn set_children(
        &mut self,
        children: Vec<(ThreadId, SharedString)>,
        cx: &mut Context<Self>,
    ) {
        if self.children != children {
            self.children = children;
            cx.notify();
        }
    }

    pub(super) fn set_plan(&mut self, plan: Option<(u64, Vec<PlanEntry>)>, cx: &mut Context<Self>) {
        if self.plan != plan {
            self.plan = plan;
            cx.notify();
        }
    }

    fn stack(&self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut cards = Vec::new();
        if !self.children.is_empty() {
            let open = self.open.contains("chat-card-children");
            let body = open.then(|| children_body(self, window, cx));
            cards.push(
                card(
                    Head {
                        id: "chat-card-children",
                        icon: IconName::Users,
                        name: "Active child threads",
                        detail: self.children.len().to_string().into(),
                        open,
                    },
                    body,
                    window,
                    cx,
                )
                .into_any_element(),
            );
        }
        if let Some((id, entries)) = &self.plan {
            let done = entries
                .iter()
                .filter(|entry| entry.status == PlanStatus::Completed)
                .count();
            let detail = format!("{done} of {} done", entries.len());
            let open = self.open.contains("chat-card-plan");
            let body = open.then(|| {
                div()
                    .id("chat-card-plan-body")
                    .px(px(space(SpaceStep::Sm, cx)))
                    .pb(px(space(SpaceStep::Sm, cx)))
                    .ui_container()
                    .child(body::plan_body(*id, entries, cx))
                    .into_any_element()
            });
            cards.push(
                card(
                    Head {
                        id: "chat-card-plan",
                        icon: IconName::ListChecks,
                        name: "Plan",
                        detail: detail.into(),
                        open,
                    },
                    body,
                    window,
                    cx,
                )
                .into_any_element(),
            );
        }
        cards
    }
}

impl Render for Cards {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .w_full()
            .gap(px(space(SpaceStep::Sm, cx)))
            .children(self.stack(window, cx))
    }
}

fn children_body(view: &Cards, window: &mut Window, cx: &mut Context<Cards>) -> AnyElement {
    let kagan = view.kagan.clone();
    let rows: Vec<AnyElement> = view
        .children
        .iter()
        .map(|(id, title)| {
            let busy = kg_core::Workspace::global(cx)
                .read(cx)
                .thread(id)
                .is_some_and(|child| child.read(cx).busy());
            let row = ElementId::Name(format!("chat-card-child-{}", id.0).into());
            let focus = crate::design::tab_stop(window, cx, row.clone());
            let open_name = format!("Open {title}");
            let tip = title.clone();
            let child = id.clone();
            let kagan = kagan.clone();
            h_flex()
                .id(row)
                .track_focus(&focus)
                .h(px(control_height(cx)))
                .gap(px(space(SpaceStep::Sm, cx)))
                .px(px(space(SpaceStep::Sm, cx)))
                .items_center()
                .rounded(cx.theme().radius)
                .hover(|line| line.bg(cx.theme().list_hover))
                .focus_visible(|line| line.border_1().border_color(cx.theme().ring))
                .type_caption(cx)
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                .ui_observe_as(Facts {
                    focus: Some(focus),
                    ..Facts::button(open_name)
                })
                .on_click(move |_, window, cx| {
                    _ = kagan.update(cx, |kagan, cx| kagan.select(child.clone(), window, cx));
                })
                .child(if busy {
                    Tone::Busy.mark(cx)
                } else {
                    Tone::Idle.mark(cx)
                })
                .child(div().min_w_0().text_ellipsis().child(title.clone()))
                .into_any_element()
        })
        .collect();
    v_flex()
        .id("chat-card-children-body")
        .pb(px(space(SpaceStep::Xs, cx)))
        .ui_container()
        .children(rows)
        .into_any_element()
}

struct Head {
    id: &'static str,
    icon: IconName,
    name: &'static str,
    detail: SharedString,
    open: bool,
}

fn card(
    head: Head,
    body: Option<AnyElement>,
    window: &mut Window,
    cx: &mut Context<Cards>,
) -> gpui::Div {
    let id = ElementId::Name(head.id.into());
    let focus = crate::design::tab_stop(window, cx, ElementId::Name(head.id.into()));
    let muted = cx.theme().muted_foreground;
    let value = format!(
        "{}, {}",
        kind::pick(head.open, "expanded", "collapsed"),
        head.detail
    );
    let view = cx.weak_entity();
    let toggle: Rc<dyn Fn(&mut App)> = {
        let view = view.clone();
        Rc::new(move |cx| flip(&view, head.id, cx))
    };
    v_flex()
        .border_1()
        .border_color(cx.theme().border)
        .rounded(cx.theme().radius)
        .bg(cx.theme().secondary)
        .child(
            work::disclosure(id, &focus, toggle, cx)
                .ui_observe_as(Facts {
                    role: Role::Button,
                    name: head.name.into(),
                    value: Some(value.into()),
                    disabled: false,
                    selected: Some(head.open),
                    focus: Some(focus.clone()),
                    hint: None,
                })
                .h(px(control_height(cx)))
                .flex()
                .gap(px(space(SpaceStep::Sm, cx)))
                .px(px(space(SpaceStep::Sm, cx)))
                .items_center()
                .border_1()
                .border_color(gpui::transparent_black())
                .text_color(if head.open {
                    cx.theme().foreground
                } else {
                    muted
                })
                .child(work::chevron(head.open, cx))
                .child(Icon::new(head.icon).xsmall().text_color(muted))
                .child(
                    div()
                        .id(ElementId::Name(format!("{}-title", head.id).into()))
                        .ui_container()
                        .type_caption(cx)
                        .child(head.name),
                )
                .child(div().flex_1())
                .child(div().type_caption(cx).text_color(muted).child(head.detail)),
        )
        .children(body.map(|body| {
            div()
                .border_t_1()
                .border_color(cx.theme().border)
                .child(body)
        }))
}

fn flip(cards: &WeakEntity<Cards>, id: &'static str, cx: &mut App) {
    _ = cards.update(cx, |cards, cx| {
        if !cards.open.remove(id) {
            cards.open.insert(id);
        }
        cx.notify();
    });
}
