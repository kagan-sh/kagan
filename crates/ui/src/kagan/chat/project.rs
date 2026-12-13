use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::popover::Popover;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, Sizable as _, h_flex};
use gpui_kit::{
    Anchor, AnyElement, Context, Focusable as _, InteractiveElement as _, IntoElement,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use kg_core::Workspace;
use kg_domain::ProjectId;

use super::ChatView;
use super::composer::{PopoverTrigger, interactive_chip};
use super::option_menu;
use crate::design::{self, SpaceStep, geometry::composer as geo, space};
use crate::kagan::AddProject;
use crate::kagan::controls::reported;
use crate::kagan::project_picker;
use crate::theme::TypeScale as _;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

pub(super) fn chip(
    view: &mut ChatView,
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
    let path = projects
        .iter()
        .find(|project| project.id == project_id)
        .map_or_else(String::new, |project| project.path.display().to_string());
    let tip = if path.is_empty() {
        name.clone()
    } else {
        format!("{name}\n{path}")
    };
    let personal = project_id == ProjectId::personal();
    let icon = if personal {
        IconName::User
    } else {
        IconName::Boxes
    };
    let label = name.clone();
    let focus = crate::kagan::tab_stop(window, cx, "chat-project-focus");
    view.project_focus = Some(focus);
    if archived {
        return Some(archived_chip(&name, &tip, icon, &label, cx));
    }
    Some(open_chip(view, &name, &tip, icon, label, window, cx))
}

fn archived_chip(
    name: &str,
    tip: &str,
    icon: IconName,
    label: &str,
    cx: &mut Context<ChatView>,
) -> AnyElement {
    let tip = tip.to_owned();
    let chip = h_flex()
        .id("chat-project-chip")
        .h(px(crate::theme::control_height(cx)))
        .px(px(space(SpaceStep::Sm, cx)))
        .gap(px(space(SpaceStep::Xs, cx)))
        .rounded(px(crate::theme::radius(cx)))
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
                .child(name.to_owned()),
        )
        .child(
            Icon::new(IconName::ChevronDown)
                .xsmall()
                .text_color(cx.theme().muted_foreground),
        );
    reported(
        "chat-project",
        Facts {
            disabled: true,
            ..Facts::button(label.to_owned())
        },
        chip,
    )
    .into_any_element()
}

fn open_chip(
    view: &ChatView,
    name: &str,
    tip: &str,
    icon: IconName,
    label: String,
    window: &mut Window,
    cx: &mut Context<ChatView>,
) -> AnyElement {
    let Some(focus) = view.project_focus.clone() else {
        return div().into_any_element();
    };
    let tip = tip.to_owned();
    let name = name.to_owned();
    let button = interactive_chip("chat-project-chip-button", &focus, cx)
        .h(px(crate::theme::control_height(cx)))
        .px(px(space(SpaceStep::Sm, cx)))
        .gap(px(space(SpaceStep::Xs, cx)))
        .rounded(px(crate::theme::radius(cx)))
        .hover(|chip| chip.bg(cx.theme().list_hover))
        .cursor_pointer()
        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        .on_key_down(
            cx.listener(|this, event: &gpui_kit::KeyDownEvent, window, cx| {
                if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                    this.toggle_project(window, cx);
                    cx.stop_propagation();
                }
            }),
        )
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
    let opened = cx.weak_entity();
    let closed = cx.weak_entity();
    let escaped = cx.weak_entity();
    let content = cx.weak_entity();
    let boundary = option_menu::place(window);
    let open = matches!(view.popover, Some(super::ActivePopover::Project(_)));
    reported(
        "chat-project",
        Facts {
            focus: Some(focus.clone()),
            ..Facts::button(label)
        },
        div()
            .capture_key_down(move |event: &gpui_kit::KeyDownEvent, window, cx| {
                if open && event.keystroke.key == "escape" {
                    _ = escaped.update(cx, |this, cx| this.close_project_to_chip(window, cx));
                    cx.stop_propagation();
                }
            })
            .child(
                Popover::new("chat-project-popover")
                    .anchor(Anchor::BottomLeft)
                    .boundary(boundary)
                    .appearance(false)
                    .open(open)
                    .on_open_change(move |open, window, cx| {
                        if *open {
                            _ = opened.update(cx, |this, cx| this.open_project(window, cx));
                        } else {
                            _ = closed.update(cx, |this, cx| this.close_project(window, cx));
                        }
                    })
                    .trigger(PopoverTrigger(button))
                    .content(move |_, window, cx| {
                        content
                            .update(cx, |this, cx| match &this.popover {
                                Some(super::ActivePopover::Project(picker)) => {
                                    Some(card(picker, &content, window, cx))
                                }
                                _ => None,
                            })
                            .ok()
                            .flatten()
                            .unwrap_or_else(|| div().into_any_element())
                    }),
            ),
    )
    .into_any_element()
}

fn card(
    picker: &project_picker::ProjectPicker,
    weak: &gpui_kit::WeakEntity<ChatView>,
    window: &mut Window,
    cx: &mut Context<ChatView>,
) -> AnyElement {
    let rows = rows(picker, weak, cx);
    let footer_index = picker.footer_index();
    let footer_selected = picker.is_footer();
    let footer_weak = weak.clone();
    let footer =
        project_picker::add_footer("chat-project", footer_selected, cx, move |_, window, cx| {
            _ = footer_weak.update(cx, |this, cx| {
                this.project_pick_at(footer_index, window, cx);
            });
        });
    design::popover::card(
        "chat-project-popover",
        design::popover::Width::At(design::popover::NARROW),
        cx,
    )
    .ui_container()
    .gap(px(crate::theme::space(crate::theme::SpaceStep::Sm, cx)))
    .capture_key_down(
        cx.listener(move |this, event: &gpui_kit::KeyDownEvent, window, cx| {
            use crate::kagan::search::CardAction;
            if event.keystroke.key.as_str() == "tab" {
                this.project_step(1, cx);
                cx.stop_propagation();
                return;
            }
            match CardAction::from_key(event.keystroke.key.as_str()) {
                Some(CardAction::Step(delta)) => this.project_step(delta, cx),
                Some(CardAction::Pick) => this.project_pick(window, cx),
                Some(CardAction::Close) => this.close_project_to_chip(window, cx),
                _ => return,
            }
            cx.stop_propagation();
        }),
    )
    .on_mouse_down_out(cx.listener(move |this, _, window, cx| this.close_project(window, cx)))
    .child(project_picker::search_field(&picker.card.input, window, cx))
    .child(rows)
    .child(footer)
    .into_any_element()
}

fn rows(
    picker: &project_picker::ProjectPicker,
    weak: &gpui_kit::WeakEntity<ChatView>,
    cx: &mut Context<ChatView>,
) -> AnyElement {
    let cursor = picker.card.search.cursor;
    let mut list: Vec<AnyElement> = picker
        .card
        .search
        .matches
        .iter()
        .enumerate()
        .map(|(index, _)| {
            let row_weak = weak.clone();
            project_picker::project_row(
                "chat-project",
                index,
                picker,
                index == cursor,
                cx,
                move |_, window, cx| {
                    _ = row_weak.update(cx, |this, cx| {
                        this.project_pick_at(index, window, cx);
                    });
                },
            )
            .into_any_element()
        })
        .collect();
    if list.is_empty() {
        list = vec![design::popover::empty_row(
            "chat-project-empty",
            "Projects",
            project_picker::empty_text(&picker.card.search.query),
            cx,
        )];
    }
    project_picker::scrolled_list("chat-project-rows", picker, list, cx)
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

    pub(super) fn project_step(&mut self, delta: isize, cx: &mut Context<Self>) {
        if let Some(super::ActivePopover::Project(picker)) = &mut self.popover {
            picker.step_wrap(delta);
        }
        cx.notify();
    }

    fn project_pick_at(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(super::ActivePopover::Project(picker)) = &mut self.popover {
            picker.card.search.cursor = index.min(picker.footer_index());
        }
        self.project_pick(window, cx);
    }

    fn project_pick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(super::ActivePopover::Project(picker)) = &self.popover else {
            return;
        };
        if picker.is_footer() {
            self.close_project(window, cx);
            cx.dispatch_action(&AddProject);
            return;
        }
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

    pub(super) fn close_project_to_chip(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.popover, Some(super::ActivePopover::Project(_))) {
            return;
        }
        self.popover = None;
        match self.project_focus.clone() {
            Some(focus) => window.focus(&focus, cx),
            None => window.focus(&self.prompt.read(cx).focus_handle(cx), cx),
        }
        cx.notify();
    }
}
