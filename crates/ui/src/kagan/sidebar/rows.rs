use crate::theme::TypeScale as _;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, ClickEvent, Context, DragMoveEvent, ElementId, Entity, FocusHandle,
    InteractiveElement as _, IntoElement, ParentElement as _, Role, SharedString, Styled as _,
    WeakEntity, Window, div, px,
};
use kg_domain::{ProjectId, ProjectKind};
use kg_kit::component::ActiveTheme as _;
use kg_kit::component::menu::{ContextMenuExt as _, PopupMenu};
use kg_kit::component::tooltip::Tooltip;
use kg_kit::component::{Icon, IconName, h_flex};

use super::order::{DragProject, Place};

use crate::design::{IconButton, Row as DesignRow};
use crate::kagan::controls::{control, tip};
use crate::theme::{FOCUS_WIDTH, SpaceStep, control_height, fixed, radius, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

use super::marks::{
    project_menu, project_text_ids, row_actions, row_marks, row_text, row_tip, thread_controls,
    thread_indent,
};
use super::{Event, Kind, Row, Sidebar};

pub(super) fn project_line(
    row: &Row,
    sidebar: &mut Sidebar,
    id: &ProjectId,
    open: bool,
    window: &mut Window,
    cx: &mut Context<Sidebar>,
) -> AnyElement {
    let face = row_line(row, sidebar, false, window, cx);
    let focused = sidebar
        .row_focus(&format!("project-{id}"))
        .is_some_and(|focus| focus.is_focused(window));
    let view = cx.entity().downgrade();
    let standard = matches!(
        row.kind,
        Kind::Project {
            kind: ProjectKind::Standard,
            ..
        }
    );
    let line = project_shell(
        id,
        row.selected,
        sidebar.drag.as_ref() == Some(id),
        sidebar.drop.as_ref(),
        cx,
    )
    .child(div().min_w_0().flex_1().child(face))
    .child(row_controls(
        RowControls {
            id: id.clone(),
            label: row.label.clone(),
            open,
            standard,
            selected: row.selected,
            menu_view: view.clone(),
        },
        focused,
        cx,
    ));
    if !standard {
        return line.into_any_element();
    }
    reorder_line(line, id, &row.label, view, cx).into_any_element()
}

pub(super) fn project_shell(
    id: &ProjectId,
    selected: bool,
    dragged: bool,
    drop: Option<&(ProjectId, Place)>,
    cx: &App,
) -> impl gpui::ParentElement + gpui::Styled + gpui::StatefulInteractiveElement + IntoElement + use<>
{
    h_flex()
        .id(ElementId::Name(format!("project-drag-{id}").into()))
        .group("project-row")
        .w_full()
        .h(px(control_height(cx)))
        .px(px(space(SpaceStep::Sm, cx)))
        .items_center()
        .rounded(cx.theme().radius)
        // One fill across the whole row, its hover controls drawn on it, so the selected row is
        // not two tones.
        .when(selected, |line| line.bg(cx.theme().sidebar_accent))
        .when(!selected, |line| {
            line.hover(|line| line.bg(cx.theme().list_hover))
        })
        .when(dragged, |line| line.opacity(crate::design::alpha::DRAGGED))
        .when(
            drop.is_some_and(|(target, place)| target == id && *place == Place::Before),
            |line| {
                line.border_t(px(crate::design::FOCUS_WIDTH))
                    .border_color(cx.theme().border)
            },
        )
        .when(
            drop.is_some_and(|(target, place)| target == id && *place == Place::After),
            |line| {
                line.border_b(px(crate::design::FOCUS_WIDTH))
                    .border_color(cx.theme().border)
            },
        )
}

pub(super) fn reorder_line(
    line: impl gpui::StatefulInteractiveElement + IntoElement,
    id: &ProjectId,
    label: &str,
    view: WeakEntity<Sidebar>,
    cx: &mut Context<Sidebar>,
) -> impl IntoElement {
    let drag = DragProject::new(id.clone(), label.to_owned());
    let move_target = id.clone();
    let drop_target = id.clone();
    let start_id = id.clone();
    line.on_drag(drag, move |drag, _, window, cx| {
        let preview = super::order::preview(drag, cx);
        let end = view.clone();
        let keys = cx.intercept_keystrokes(|event, window, cx| {
            if event.keystroke.key == "escape" && cx.stop_active_drag(window) {
                cx.stop_propagation();
            }
        });
        _ = view.update(cx, |this, cx| {
            this.drag = Some(start_id.clone());
            this.drop = None;
            this.drag_keys = Some(keys);
            cx.notify();
        });
        cx.observe_release_in(&preview, window, move |_, _, cx| {
            _ = end.update(cx, |this, cx| {
                this.drag = None;
                this.drop = None;
                this.drag_keys = None;
                cx.notify();
            });
        })
        .detach();
        preview
    })
    .on_drag_move(
        cx.listener(move |this, event: &DragMoveEvent<DragProject>, _, cx| {
            let from = event.drag(cx).id.clone();
            let inside = event.bounds.contains(&event.event.position);
            let next = if inside {
                let place = super::order::place_at(event.bounds, event.event.position);
                if super::order::noop_gap(&from, &move_target, place, &this.listing.projects) {
                    None
                } else {
                    Some((move_target.clone(), place))
                }
            } else if this
                .drop
                .as_ref()
                .is_some_and(|(target, _)| target == &move_target)
            {
                None
            } else {
                return;
            };
            if this.drop != next {
                this.drop = next;
                cx.notify();
            }
        }),
    )
    .on_drop(cx.listener(move |this, drag: &DragProject, _, cx| {
        let Some((_, place)) = this
            .drop
            .take()
            .filter(|(target, _)| target == &drop_target)
        else {
            this.drag = None;
            this.drag_keys = None;
            cx.notify();
            return;
        };
        this.drag = None;
        this.drag_keys = None;
        if let Some(before) = super::order::before_of(&this.listing.projects, &drop_target, place) {
            cx.emit(Event::Reorder {
                id: drag.id.clone(),
                before: before.into_option(),
            });
        }
        cx.notify();
    }))
}

// What a project row's hover controls need: its own id and words, and the menu its `...` opens.
struct RowControls {
    id: ProjectId,
    label: SharedString,
    open: bool,
    standard: bool,
    selected: bool,
    menu_view: WeakEntity<Sidebar>,
}

// The fold chevron, New thread and the project menu. The chosen row keeps them in view, faint,
// and they take their room from the name; every other row draws them over the name's tail on
// hover or focus, so a long name keeps its whole width.
fn row_controls(controls: RowControls, focused: bool, cx: &mut Context<Sidebar>) -> AnyElement {
    let RowControls {
        id,
        label,
        open,
        standard,
        selected,
        menu_view,
    } = controls;
    let disclose = if open {
        format!("Hide threads in {label}")
    } else {
        format!("Show threads in {label}")
    };
    let icon = if open {
        IconName::ChevronDown
    } else {
        IconName::ChevronRight
    };
    let started = format!("New thread in {label}");
    let (hide_id, start_id) = (id.clone(), id.clone());
    let fill = if selected {
        cx.theme().sidebar_accent
    } else {
        crate::theme::sky(cx)
    };
    let project = id.clone();
    let buttons = h_flex()
        .h_full()
        .items_center()
        .bg(fill)
        .when(!selected, |solid| {
            let hover = cx.theme().list_hover;
            solid.group_hover("project-row", move |solid| solid.bg(hover))
        })
        .child(
            h_flex()
                .id(ElementId::Name(format!("project-disclose-{id}").into()))
                .w(px(fixed::ICON_SLOT))
                .flex_shrink_0()
                .ui_observe_as(Facts::button(disclose.clone()))
                .child(icon_button(
                    &format!("project-disclose-{id}"),
                    disclose.clone(),
                    disclose,
                    icon,
                    cx.listener(move |this, _, _, cx| {
                        this.toggle_project(hide_id.clone(), cx);
                    }),
                )),
        )
        .child(icon_command(
            format!("project-new-{id}"),
            started.clone(),
            tip(&started, &crate::kagan::actions::NewThread, cx),
            IconName::Plus,
            cx.listener(move |_, _, _, cx| {
                cx.emit(Event::Project(start_id.clone()));
            }),
        ))
        .when(standard, |controls| {
            controls.child(control(
                ElementId::Name(format!("project-actions-{id}").into()),
                Facts::button("Project actions"),
                IconButton::new(
                    format!("project-actions-control-{id}"),
                    IconName::Ellipsis,
                    "Project actions",
                )
                .skip_tab()
                .menu(move |menu, _, _| project_menu(menu, project.clone(), menu_view.clone())),
            ))
        });
    if selected {
        return div()
            .flex_shrink_0()
            .flex()
            .items_center()
            .pl(px(space(SpaceStep::Sm, cx)))
            .when(!focused, |controls| controls.opacity(crate::design::FAINT))
            .group_hover("project-row", |controls| {
                controls.opacity(crate::design::alpha::SHOWN)
            })
            .child(buttons)
            .into_any_element();
    }
    div()
        .absolute()
        .top_0()
        .bottom_0()
        .right(px(space(SpaceStep::Sm, cx)))
        .flex()
        .items_center()
        .when(!focused, gpui::Styled::invisible)
        .group_hover("project-row", gpui::Styled::visible)
        .child(buttons)
        .into_any_element()
}

pub(super) fn icon_command(
    id: String,
    name: String,
    tooltip: String,
    icon: impl Into<Icon>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let facts = Facts::button(name.clone());
    let button = icon_button(&id, name, tooltip, icon, on_click);
    control(ElementId::Name(id.into()), facts, button)
}

pub(super) fn icon_button(
    id: &str,
    name: String,
    tooltip: String,
    icon: impl Into<Icon>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> IconButton {
    IconButton::new(format!("{id}-control"), icon, name)
        .tooltip(tooltip)
        // A row is the one Tab stop; its hover controls are reached by hover, click or keys.
        .skip_tab()
        .on_click(on_click)
}

pub(super) fn row_identity(kind: &Kind) -> String {
    match kind {
        Kind::Project { id, .. } => format!("{}{id}", super::PROJECT_ROW),
        Kind::Thread { id, .. } => super::thread_row(id),
    }
}

pub(super) fn row_line(
    row: &Row,
    sidebar: &mut Sidebar,
    inset: bool,
    window: &mut Window,
    cx: &mut Context<Sidebar>,
) -> AnyElement {
    let id = row_identity(&row.kind);
    let focus = crate::design::tab_stop(window, cx, SharedString::from(id.clone()));
    sidebar.add_row(id.clone(), focus.clone());
    let focused = focus.is_focused(window);
    let popup = match &row.kind {
        Kind::Thread { id, .. } => sidebar.menu_for(id),
        Kind::Project { .. } => None,
    };
    let face = row_face(row, id, focus, focused, inset, popup, cx);
    let line = div().w_full();
    if let Some(depth) = thread_indent(&row.kind) {
        line.pl(px(depth)).child(
            div()
                .border_l_1()
                .border_color(cx.theme().border)
                .child(face),
        )
    } else {
        line.child(face)
    }
    .into_any_element()
}

pub(super) fn row_face(
    row: &Row,
    id: String,
    focus: FocusHandle,
    focused: bool,
    inset: bool,
    popup: Option<Entity<PopupMenu>>,
    cx: &mut Context<Sidebar>,
) -> AnyElement {
    let kind = &row.kind;
    let project = matches!(kind, Kind::Project { .. });
    let name = match kind {
        Kind::Project { name, .. } => name.clone(),
        Kind::Thread { .. } => row.label.clone(),
    };
    let detail = row.detail.clone();
    let tip = row_tip(row);
    let (state, mark, pin) = row_marks(kind, cx);
    let (name_id, suffix_id) = project_text_ids(kind, detail.is_some());
    let height = if project {
        control_height(cx)
    } else {
        crate::kagan::layout::presets::thread_row_height(cx)
    };
    if project {
        let face = div()
            .id(ElementId::Name(id.into()))
            .group("thread-row")
            .h(px(height))
            .w_full()
            .min_h(px(height))
            .max_h(px(height))
            .flex_shrink_0()
            .when(inset, |line| {
                line.px(px(space(SpaceStep::Sm, cx) - FOCUS_WIDTH))
            })
            .gap(px(
                space(SpaceStep::Sm, cx) - if inset { 0. } else { FOCUS_WIDTH }
            ))
            .flex()
            .items_center()
            .rounded(px(radius(cx)))
            .type_caption(cx)
            .text_color(cx.theme().muted_foreground)
            .border(px(FOCUS_WIDTH))
            .border_color(cx.theme().transparent)
            .focus_visible(|line| line.border_color(cx.theme().ring))
            .when(row.selected, |line| line.bg(cx.theme().sidebar_accent))
            .when(mark.is_none() && inset, |line| {
                line.child(div().w(px(fixed::MARK_SLOT)).flex_shrink_0())
            })
            .when_some(mark, gpui::ParentElement::child)
            .child(row_text(name, detail, name_id, suffix_id, cx))
            .when_some(pin, gpui::ParentElement::child);
        return row_interaction(face, row, focus, state, tip, cx);
    }
    let title = h_flex()
        .flex_1()
        .min_w_0()
        .child(row_text(name, detail, name_id, suffix_id, cx))
        .when_some(pin, gpui::ParentElement::child);
    let mut line = DesignRow::new(id, title)
        .selected(row.selected)
        .focused(focused || popup.is_some());
    if let Some(mark) = mark {
        line = line.leading(mark);
    }
    if let Some(action) = thread_controls(kind, popup, cx) {
        line = line.trailing(action);
    }
    let face = line
        .build(cx)
        .type_body(cx)
        .when(row.selected, kg_kit::component::StyledExt::font_medium);
    row_interaction(face, row, focus, state, tip, cx)
}

fn row_interaction<E>(
    face: E,
    row: &Row,
    focus: FocusHandle,
    state: Option<SharedString>,
    tip: SharedString,
    cx: &mut Context<Sidebar>,
) -> AnyElement
where
    E: gpui::StatefulInteractiveElement
        + gpui::prelude::FluentBuilder
        + gpui::Styled
        + gpui::ParentElement
        + crate::ui_observe::UiObserveExt,
{
    let kind = &row.kind;
    let face = face
        .key_context("SidebarRow")
        .role(Role::TreeItem)
        .aria_label(row.label.clone())
        .aria_selected(row.selected)
        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        .ui_observe_as(Facts {
            role: Role::TreeItem,
            name: row.label.clone(),
            value: if row.open { Some("open".into()) } else { state },
            disabled: false,
            selected: Some(row.selected),
            focus: Some(focus),
            hint: Some(row_tip(row)),
        });
    let face = row_actions(face, kind, cx);
    if let Kind::Project {
        id,
        kind: ProjectKind::Standard,
        ..
    } = kind
    {
        let project = id.clone();
        let view = cx.entity().downgrade();
        return face
            .context_menu(move |menu, _, _| project_menu(menu, project.clone(), view.clone()))
            .into_any_element();
    }
    face.into_any_element()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use gpui::{
        AppContext as _, Context, IntoElement, ParentElement as _, Render, Styled as _,
        TestAppContext, Window, div,
    };
    use kg_domain::{ProjectId, ProjectKind};

    use super::row_face;
    use crate::kagan::sidebar::{Kind, Row, Sidebar};
    use crate::tests::kagan::open;
    use crate::theme::{Density, ThemeState};

    struct FaceHarness {
        sidebar: gpui::Entity<Sidebar>,
        focus: gpui::FocusHandle,
    }

    impl Render for FaceHarness {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let row = Row {
                kind: Kind::Project {
                    id: ProjectId("density-test".into()),
                    name: "Alpha".into(),
                    path: PathBuf::from("/tmp/alpha"),
                    open: false,
                    kind: ProjectKind::Standard,
                },
                label: "Alpha".into(),
                detail: Some("detail".into()),
                open: false,
                selected: false,
            };
            let focus = self.focus.clone();
            let face = self.sidebar.update(cx, |_, cx| {
                row_face(
                    &row,
                    "density-test-row".into(),
                    focus,
                    false,
                    true,
                    None,
                    cx,
                )
            });
            div().size_full().child(face)
        }
    }

    #[gpui::test]
    fn inset_project_row_keeps_fixed_mark_slot_across_densities(cx: &mut TestAppContext) {
        let (kagan, _window, _data) = open(cx);
        let sidebar = kagan.read_with(cx, |kagan, _| kagan.sidebar.clone());
        let handle = cx.add_window(|_, cx| FaceHarness {
            sidebar,
            focus: cx.focus_handle(),
        });
        let window: gpui::AnyWindowHandle = handle.into();
        let slot_at = |density: Density, cx: &mut TestAppContext| -> f32 {
            let inset_and_gap = cx.update(|cx| {
                ThemeState::global(cx).update(cx, |state, cx| {
                    state.density = density;
                    cx.notify();
                });
                2. * crate::theme::space(crate::theme::SpaceStep::Sm, cx)
            });
            cx.run_until_parked();
            let x = cx
                .update_window(window, |_, window, _| {
                    crate::ui_registry::bounds(window, "project-name-density-test")
                        .expect("project name bounds")
                        .origin
                        .x
                        .as_f32()
                })
                .unwrap();
            x - inset_and_gap
        };
        for density in [Density::Compact, Density::Default, Density::Roomy] {
            let slot = slot_at(density, cx);
            assert!(
                (slot - crate::theme::fixed::MARK_SLOT).abs() < 0.01,
                "mark slot at {density:?} was {slot}, expected {}",
                crate::theme::fixed::MARK_SLOT
            );
        }
    }
}
