use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, Context, ElementId, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, Styled as _, WeakEntity, div,
};
use gpui::{ClickEvent, Window};
use kg_domain::{AutomationOp, Op, ProjectId, SettingsOp};
use kg_kit::component::menu::{PopupMenu, PopupMenuItem, ShowContextMenu};
use kg_kit::component::{Icon, IconName, h_flex};

use crate::design::IconButton;
use crate::kagan::actions::{
    ArchiveThread, CopyThreadId, MoveThread, NewThread, RenameThread, ThreadActions, TogglePinned,
};
use crate::kagan::shown::state::ThreadPick;

use crate::kagan::controls::{control, menu_popup, tip};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

use crate::kagan::sidebar::state::{
    ActivateRow, Collapse, EnterRow, Event, Expand, FocusNextRow, FocusPreviousRow, Fold, Kind,
    Sidebar,
};

pub(super) fn activate_event(kind: &Kind) -> Event {
    match kind {
        Kind::Project { id, .. } => Event::Project(id.clone()),
        Kind::Thread { id, .. } => Event::Thread(id.clone()),
    }
}

pub(super) fn enter_event(kind: &Kind) -> Event {
    match kind {
        Kind::Project { id, .. } => Event::Start(id.clone()),
        Kind::Thread { id, .. } => Event::Thread(id.clone()),
    }
}

pub(super) fn row_actions<E: gpui::StatefulInteractiveElement + gpui::prelude::FluentBuilder>(
    face: E,
    kind: &Kind,
    cx: &mut Context<Sidebar>,
) -> E {
    let fold = match kind {
        Kind::Project { id, .. } => Some(Fold::Project(id.clone())),
        Kind::Thread {
            id, children: true, ..
        } => Some(Fold::Thread(id.clone())),
        Kind::Thread {
            children: false, ..
        } => None,
    };
    let project_id = if let Kind::Project { id, .. } = kind {
        Some(id.clone())
    } else {
        None
    };
    let (activate, enter, click) = (kind.clone(), kind.clone(), kind.clone());
    let menu = if let Kind::Thread { id, .. } = kind {
        Some(id.clone())
    } else {
        None
    };
    face.on_action(cx.listener(move |_, _: &ActivateRow, _, cx| {
        cx.emit(activate_event(&activate));
    }))
    .on_action(cx.listener(move |_, _: &EnterRow, _, cx| {
        cx.emit(enter_event(&enter));
    }))
    .on_action(cx.listener(|this, _: &FocusPreviousRow, window, cx| {
        this.focus_row(false, window, cx);
    }))
    .on_action(cx.listener(|this, _: &FocusNextRow, window, cx| {
        this.focus_row(true, window, cx);
    }))
    .when_some(menu, |line, id| {
        let (archive, pin, rename, copy, move_row, actions, context) = (
            id.clone(),
            id.clone(),
            id.clone(),
            id.clone(),
            id.clone(),
            id.clone(),
            id,
        );
        line.on_action(cx.listener(move |_, _: &ThreadActions, _, cx| {
            cx.emit(Event::ThreadActions(actions.clone()));
        }))
        // Shift+F10, the fixed key the shortcut sheet lists, opens the same menu as `...`.
        .on_action(cx.listener(move |_, _: &ShowContextMenu, _, cx| {
            cx.emit(Event::ThreadActions(context.clone()));
        }))
        .on_action(cx.listener(move |_, _: &ArchiveThread, _, cx| {
            cx.emit(Event::RowPick(archive.clone(), ThreadPick::Archive));
        }))
        .on_action(cx.listener(move |_, _: &TogglePinned, _, cx| {
            cx.emit(Event::RowPick(pin.clone(), ThreadPick::Pin));
        }))
        .on_action(cx.listener(move |_, _: &RenameThread, _, cx| {
            cx.emit(Event::RowPick(rename.clone(), ThreadPick::Rename));
        }))
        .on_action(cx.listener(move |_, _: &CopyThreadId, _, cx| {
            cx.emit(Event::RowPick(copy.clone(), ThreadPick::CopyId));
        }))
        .on_action(cx.listener(move |_, _: &MoveThread, _, cx| {
            cx.emit(Event::MoveThread(move_row.clone()));
        }))
    })
    .when_some(fold, |line, fold| {
        let (collapse, expand) = (fold.clone(), fold);
        line.on_action(cx.listener(move |this, _: &Collapse, _, cx| {
            this.set_fold(collapse.clone(), false, cx);
        }))
        .on_action(cx.listener(move |this, _: &Expand, _, cx| {
            this.set_fold(expand.clone(), true, cx);
        }))
    })
    .when_some(project_id, |line, project| {
        line.on_action(cx.listener(move |_, _: &NewThread, _, cx| {
            cx.emit(Event::Project(project.clone()));
        }))
    })
    .on_click(cx.listener(move |_, _, _, cx| cx.emit(activate_event(&click))))
}

pub(super) fn thread_controls(
    kind: &Kind,
    popup: Option<Entity<PopupMenu>>,
    cx: &mut Context<Sidebar>,
) -> Option<AnyElement> {
    let Kind::Thread {
        id,
        children,
        expanded,
        ..
    } = kind
    else {
        return None;
    };
    let thread = id.clone();
    let menu = thread.clone();
    let controls = h_flex()
        .items_center()
        .when(*children, |controls| {
            let disclose = if *expanded {
                "Hide child threads"
            } else {
                "Show child threads"
            };
            controls.child(icon_command(
                format!("thread-disclose-{thread}"),
                disclose.to_owned(),
                disclose.to_owned(),
                if *expanded {
                    IconName::ChevronDown
                } else {
                    IconName::ChevronRight
                },
                cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.toggle_thread(thread.clone(), cx);
                }),
            ))
        })
        .child(
            div()
                .relative()
                .child(icon_command(
                    format!("thread-actions-{menu}"),
                    "Thread actions".to_owned(),
                    tip("Thread actions", &ThreadActions, cx),
                    IconName::Ellipsis,
                    cx.listener(move |_, _, _, cx| {
                        cx.stop_propagation();
                        cx.emit(Event::ThreadActions(menu.clone()));
                    }),
                ))
                .when_some(popup, |wrap, popup| {
                    wrap.child(menu_popup(
                        &popup,
                        "thread-menu-layer",
                        "popup-menu",
                        "Thread actions",
                    ))
                }),
        );
    Some(controls.into_any_element())
}

fn project_page_item(project: &ProjectId, id: &'static str, label: &'static str) -> PopupMenuItem {
    let project = project.clone();
    PopupMenuItem::element(move |_, _| {
        div()
            .id(id)
            .ui_observe_as(Facts {
                role: Role::MenuItem,
                ..Facts::button(label)
            })
            .child(label)
    })
    .on_click(move |_, _, cx| {
        crate::kagan::dispatch::logged(
            Op::Settings(SettingsOp::Project {
                id: project.clone(),
            }),
            cx,
        );
    })
}

fn project_automations_item(project: &ProjectId) -> PopupMenuItem {
    let project = project.clone();
    PopupMenuItem::element(move |_, _| {
        div()
            .id("project-automations-menu")
            .ui_observe_as(Facts {
                role: Role::MenuItem,
                ..Facts::button("Automations…")
            })
            .child("Automations…")
    })
    .on_click(move |_, _, cx| {
        crate::kagan::dispatch::logged(
            Op::Automation(AutomationOp::Open {
                project_id: Some(project.clone()),
            }),
            cx,
        );
    })
}

pub(super) fn project_menu(
    menu: PopupMenu,
    project: ProjectId,
    view: WeakEntity<Sidebar>,
) -> PopupMenu {
    let settings = project_page_item(&project, "project-settings", "Project settings…");
    let automations = project_automations_item(&project);
    let rules_view = view.clone();
    let rules_project = project.clone();
    menu.item(settings)
        .item(automations)
        .item(
            PopupMenuItem::element(|_, _| {
                div()
                    .id("project-agent-rules")
                    .ui_observe_as(Facts {
                        role: Role::MenuItem,
                        ..Facts::button("Agent rules…")
                    })
                    .child("Agent rules…")
            })
            .on_click(move |_, _, cx| {
                _ = rules_view.update(cx, |_, cx| {
                    cx.emit(Event::AgentRules(rules_project.clone()));
                });
            }),
        )
        .item(
            PopupMenuItem::element(|_, _| {
                div()
                    .id("project-remove")
                    .ui_observe_as(Facts {
                        role: Role::MenuItem,
                        ..Facts::button("Remove project…")
                    })
                    .child("Remove project…")
            })
            .on_click(move |event, _, cx| {
                let Some(action) = crate::kagan::person::PersonAction::from_click(event) else {
                    return;
                };
                _ = view.update(cx, |_, cx| {
                    cx.emit(Event::RemoveProject(
                        project.clone(),
                        std::cell::RefCell::new(Some(action)),
                    ));
                });
            }),
        )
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
