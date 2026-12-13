use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, AnyElement, Context, ElementId, Focusable as _, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    anchored, deferred, div, px,
};
use kg_core::Workspace;
use kg_domain::ProjectId;

use super::ChatView;
use super::composer::interactive_chip;
use crate::design::{self, SpaceStep, geometry::composer as geo, space};
use crate::kagan::AddProject;
use crate::kagan::controls::{control, reported};
use crate::kagan::project_picker;
use crate::theme::TypeScale as _;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

pub(super) fn chip(
    view: &ChatView,
    window: &mut Window,
    cx: &mut Context<ChatView>,
) -> Option<AnyElement> {
    let workspace = Workspace::global(cx);
    let workspace = workspace.read(cx);
    let thread = workspace.thread(view.thread())?;
    let record = thread.read(cx).record();
    let project_id = record.project_id.clone();
    let archived = record.archived_at.is_some();
    let projects: Vec<kg_domain::Project> = workspace.sidebar(cx).projects.clone();
    let suffixes = crate::kagan::sidebar::parent_suffixes(&projects);
    let name = crate::kagan::sidebar::project_name(&projects, &suffixes, &project_id);
    let tip = name.clone();
    let personal = project_id == ProjectId::personal();
    let icon = if personal {
        IconName::User
    } else {
        IconName::Boxes
    };
    let focus = crate::kagan::tab_stop(window, cx, "chat-project-focus");
    let weak = cx.weak_entity();
    let label = name.clone();
    let chip = interactive_chip("chat-project-chip", &focus, cx)
        .h(px(crate::theme::control_height(cx)))
        .px(px(space(SpaceStep::Sm, cx)))
        .gap(px(space(SpaceStep::Xs, cx)))
        .rounded(px(crate::theme::radius(cx)))
        .when(!archived, |chip| {
            chip.hover(|row| row.bg(cx.theme().list_hover))
                .cursor_pointer()
                .on_click(move |_, window, cx| {
                    _ = weak.update(cx, |this, cx| this.toggle_project(window, cx));
                })
        })
        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        .child(
            Icon::new(icon)
                .xsmall()
                .text_color(cx.theme().muted_foreground),
        )
        .child(
            div()
                .min_w_0()
                .max_w(px(geo::PROJECT_CHIP_MAX))
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .type_caption(cx)
                .child(name),
        )
        .child(
            Icon::new(IconName::ChevronDown)
                .xsmall()
                .text_color(cx.theme().muted_foreground),
        );
    Some(
        reported(
            "chat-project",
            Facts {
                disabled: archived,
                focus: Some(focus),
                ..Facts::button(label)
            },
            chip,
        )
        .into_any_element(),
    )
}

pub(super) fn popover(
    view: &mut ChatView,
    window: &mut Window,
    cx: &mut Context<ChatView>,
) -> Option<AnyElement> {
    let Some(super::ActivePopover::Project(picker)) = &view.popover else {
        return None;
    };
    let card = design::popover::card(
        "chat-project-popover",
        design::popover::Width::At(design::popover::NARROW),
        cx,
    )
    .ui_container()
    .gap(px(crate::theme::space(crate::theme::SpaceStep::Sm, cx)))
    .capture_key_down(
        cx.listener(move |this, event: &gpui_kit::KeyDownEvent, window, cx| {
            use crate::kagan::search::CardAction;
            match CardAction::from_key(event.keystroke.key.as_str()) {
                Some(CardAction::Step(delta)) => this.project_step(delta, cx),
                Some(CardAction::Pick) => this.project_pick(window, cx),
                Some(CardAction::Close) => this.close_project(window, cx),
                _ => return,
            }
            cx.stop_propagation();
        }),
    )
    .on_mouse_down_out(cx.listener(move |this, _, window, cx| this.close_project(window, cx)))
    .child(project_picker::search_field(&picker.card.input, window, cx))
    .child(rows(view, window, cx))
    .child(
        div()
            .w_full()
            .border_t_1()
            .border_color(cx.theme().border)
            .ui_container(),
    )
    .child(add_footer(cx));
    Some(
        div()
            .absolute()
            .bottom_0()
            .left_0()
            .w_0()
            .h_0()
            .child(deferred(
                anchored()
                    .anchor(Anchor::BottomLeft)
                    .snap_to_window_with_margin(gpui_kit::Edges::all(px(crate::theme::space(
                        crate::theme::SpaceStep::Sm,
                        cx,
                    ))))
                    .child(card),
            ))
            .into_any_element(),
    )
}

fn add_footer(cx: &mut Context<ChatView>) -> AnyElement {
    let row = design::Row::new("chat-project-add-row", {
        h_flex()
            .gap(px(space(SpaceStep::Sm, cx)))
            .child(
                Icon::new(IconName::Plus)
                    .xsmall()
                    .text_color(cx.theme().muted_foreground),
            )
            .child(div().type_body(cx).child("Add project").ui_container())
            .into_any_element()
    })
    .build(cx)
    .on_click(cx.listener(|this, _, window, cx| {
        this.popover = None;
        cx.notify();
        window.focus(&this.prompt.read(cx).focus_handle(cx), cx);
        cx.dispatch_action(&AddProject);
    }));
    control(
        ElementId::Name("chat-project-add".into()),
        Facts {
            role: Role::MenuItem,
            ..Facts::button("Add project")
        },
        row,
    )
    .into_any_element()
}

fn rows(view: &ChatView, _window: &mut Window, cx: &mut Context<ChatView>) -> AnyElement {
    let Some(super::ActivePopover::Project(picker)) = &view.popover else {
        return div().into_any_element();
    };
    let cursor = picker.card.search.cursor;
    let weak = cx.weak_entity();
    let rows: Vec<AnyElement> = picker
        .card
        .search
        .matches
        .iter()
        .enumerate()
        .map(|(index, project)| {
            let name = project_picker::label(&picker.projects, &picker.suffixes, &project.id);
            let shown = SharedString::from(name.clone());
            let title = div()
                .id(ElementId::Name(
                    format!("chat-project-{}-label", project.id.0).into(),
                ))
                .ui_container()
                .max_w(px(crate::design::fixed::MOVE_NAME))
                .min_w_0()
                .text_ellipsis()
                .child(name.clone());
            let current = project.id == picker.current;
            let mark = current.then(|| {
                div()
                    .ui_container()
                    .child(
                        Icon::new(IconName::Check)
                            .xsmall()
                            .text_color(cx.theme().foreground),
                    )
                    .into_any_element()
            });
            let row = design::Row::new(format!("chat-project-{}-row", project.id.0), title)
                .selected(index == cursor)
                .trailing(design::choice::slot(mark))
                .build(cx)
                .on_click({
                    let weak = weak.clone();
                    move |_, window, cx| {
                        _ = weak.update(cx, |this, cx| {
                            this.project_pick_at(index, window, cx);
                        });
                    }
                });
            control(
                ElementId::Name(format!("chat-project-{}", project.id.0).into()),
                Facts {
                    selected: Some(index == cursor),
                    ..Facts::button(shown.to_string())
                },
                row,
            )
            .into_any_element()
        })
        .collect();
    let rows = if rows.is_empty() {
        vec![design::popover::empty_row(
            "chat-project-empty",
            "Projects",
            project_picker::empty_text(&picker.card.search.query),
            cx,
        )]
    } else {
        rows
    };
    design::popover::scrolled_list(
        "chat-project-rows",
        &picker.card.scroll,
        px(design::ROW_ONE_LINE * 8.),
        rows,
        cx.theme().popover,
        cx,
    )
    .into_any_element()
}

impl ChatView {
    pub(super) fn toggle_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.popover, Some(super::ActivePopover::Project(_))) {
            self.close_project(window, cx);
            return;
        }
        self.open_project(window, cx);
    }

    fn open_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.archived(cx) {
            return;
        }
        let workspace = Workspace::global(cx);
        let (projects, current) = workspace.read(cx).thread(&self.thread).map_or_else(
            || (Vec::new(), ProjectId::personal()),
            |thread| {
                let record = thread.read(cx).record();
                let projects: Vec<kg_domain::Project> =
                    workspace.read(cx).sidebar(cx).projects.clone();
                (projects, record.project_id.clone())
            },
        );
        if projects.is_empty() {
            return;
        }
        self.popover = None;
        let picker = project_picker::ProjectPicker::new(projects, current, window, cx, {
            move |this: &mut Self, event: &gpui_kit::component::input::InputEvent, window, cx| {
                use gpui_kit::component::input::InputEvent as E;
                match event {
                    E::Change => this.project_search(cx),
                    E::PressEnter { .. } => this.project_pick(window, cx),
                    E::Focus | E::Blur => {}
                }
            }
        });
        picker.card.focus(window, cx);
        self.popover = Some(super::ActivePopover::Project(picker));
        cx.notify();
    }

    fn project_search(&mut self, cx: &mut Context<Self>) {
        if let Some(super::ActivePopover::Project(picker)) = &mut self.popover {
            picker.apply_query(cx);
        }
        cx.notify();
    }

    fn project_step(&mut self, delta: isize, cx: &mut Context<Self>) {
        if let Some(super::ActivePopover::Project(picker)) = &mut self.popover {
            picker.card.step(delta);
        }
        cx.notify();
    }

    fn project_pick_at(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(super::ActivePopover::Project(picker)) = &mut self.popover {
            picker.card.search.cursor = index;
        }
        self.project_pick(window, cx);
    }

    fn project_pick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(super::ActivePopover::Project(picker)) = &self.popover else {
            return;
        };
        let Some(project) = picker.selected() else {
            return;
        };
        if project == picker.current {
            self.close_project(window, cx);
            return;
        }
        let id = self.thread.clone();
        self.popover = None;
        cx.notify();
        let kagan = self.kagan.clone();
        _ = kagan.update(cx, |kagan, cx| kagan.move_thread(&id, project, cx));
        window.focus(&self.prompt.read(cx).focus_handle(cx), cx);
    }

    fn close_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.popover, Some(super::ActivePopover::Project(_))) {
            return;
        }
        self.popover = None;
        window.focus(&self.prompt.read(cx).focus_handle(cx), cx);
        cx.notify();
    }
}
