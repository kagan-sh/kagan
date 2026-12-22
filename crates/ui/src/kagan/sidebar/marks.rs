use std::collections::{BTreeMap, BTreeSet};
use std::path::Component;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, Context, ElementId, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, SharedString, StatefulInteractiveElement as _, Styled as _,
    WeakEntity, div, px,
};
use kg_domain::{AutomationOp, Op, Project, ProjectId, ProjectKind, SettingsOp};
use kg_kit::component::ActiveTheme as _;
use kg_kit::component::menu::{PopupMenu, PopupMenuItem, ShowContextMenu};
use kg_kit::component::{Icon, IconName, Sizable as _, h_flex};

use super::rows::icon_command;
use crate::design::{Glyph as SealGlyph, Seal};
use crate::kagan::actions::{
    ArchiveThread, CopyThreadId, MoveThread, NewThread, RenameThread, ThreadActions, TogglePinned,
};
use crate::kagan::shown::ThreadPick;

use crate::kagan::controls::{menu_popup, state_mark, tip};
use crate::theme::Tone;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

use super::{
    ActivateRow, Collapse, EnterRow, Event, Expand, FocusNextRow, FocusPreviousRow, Fold, Kind,
    Row, Sidebar,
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

// At the narrowest sidebar a row is 175 points wide. Past three levels the indent alone would push
// the row's actions off the edge, so deeper threads share the third level's indent.
const MAX_INDENT_LEVELS: u16 = 3;

pub(super) fn thread_indent(kind: &Kind) -> Option<f32> {
    match kind {
        Kind::Thread { depth, .. } if *depth > 0 => {
            Some(crate::design::fixed::CHILD_INDENT * f32::from((*depth).min(MAX_INDENT_LEVELS)))
        }
        _ => None,
    }
}

const PERSONAL_TIP: &str = "Threads that are not in a project. Each one gets its own folder.";

pub(super) fn row_tip(row: &Row) -> SharedString {
    match &row.kind {
        Kind::Project {
            kind: ProjectKind::Personal,
            ..
        } => PERSONAL_TIP.into(),
        Kind::Project { name, path, .. } if path.as_os_str().is_empty() => name.clone(),
        Kind::Project { name, path, .. } => format!("{name} · {}", path.display()).into(),
        Kind::Thread { .. } => row.label.clone(),
    }
}

pub(super) fn project_text_ids(kind: &Kind, detail: bool) -> (Option<String>, Option<String>) {
    match kind {
        Kind::Project { id, .. } if detail => (
            Some(format!("project-name-{id}")),
            Some(format!("project-suffix-{id}")),
        ),
        _ => (None, None),
    }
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
            .on_click(move |_, _, cx| {
                _ = view.update(cx, |_, cx| cx.emit(Event::RemoveProject(project.clone())));
            }),
        )
}

pub(super) fn row_marks(
    kind: &Kind,
    cx: &mut App,
) -> (Option<SharedString>, Option<AnyElement>, Option<AnyElement>) {
    match kind {
        Kind::Thread {
            id,
            indicator,
            pinned,
            muted,
            agent,
            link,
            provider,
            custom_icon,
            ..
        } => (
            Some(indicator.label().into()),
            Some(seal(
                &id.0,
                crate::kagan::attention::tone(*indicator),
                *agent,
                *link,
                provider,
                custom_icon.clone(),
                cx,
            )),
            (*pinned || *muted).then(|| {
                h_flex()
                    .flex_shrink_0()
                    .children(pinned.then(|| {
                        state_mark(
                            format!("thread-pinned-{id}"),
                            kg_kit::icons::IconName::Pin,
                            "Pinned",
                            cx,
                        )
                    }))
                    .children(muted.then(|| {
                        state_mark(
                            format!("thread-muted-{id}"),
                            kg_kit::icons::IconName::BellMinus,
                            "Notifications muted",
                            cx,
                        )
                    }))
                    .into_any_element()
            }),
        ),
        Kind::Project { .. } => (None, None, None),
    }
}

// A finished turn the person has not opened shows a small check at the seal's corner, and goes
// when opening the thread marks it read. Idle keeps the plain seal.
fn seal(
    id: &str,
    tone: Tone,
    agent: Option<(&'static str, &'static str)>,
    link: kg_domain::Link,
    provider: &str,
    custom_icon: Option<std::sync::Arc<[u8]>>,
    cx: &mut App,
) -> AnyElement {
    let seal = Seal::new(
        id,
        tone,
        seal_glyph(agent, link, custom_icon),
        seal_name(agent, link, provider, cx),
    )
    .build(cx);
    if tone != Tone::Done {
        return seal;
    }
    let mark = crate::theme::fixed::MARK_SLOT / 2.;
    div()
        .relative()
        .size(px(crate::theme::fixed::MARK_SLOT))
        .flex_shrink_0()
        .child(seal)
        .child(
            div()
                .id(ElementId::Name(format!("thread-done-{id}").into()))
                .absolute()
                .right(px(-crate::theme::fixed::GAP_TIGHT))
                .bottom(px(-crate::theme::fixed::GAP_TIGHT))
                .ui_container()
                .aria_label("done")
                .text_color(tone.color(cx))
                .child(Icon::new(IconName::Check).with_size(px(mark))),
        )
        .into_any_element()
}

fn seal_glyph(
    agent: Option<(&'static str, &'static str)>,
    link: kg_domain::Link,
    custom_icon: Option<std::sync::Arc<[u8]>>,
) -> SealGlyph {
    match agent {
        Some((_, path)) => SealGlyph::Agent(path),
        None => match custom_icon {
            Some(bytes) => SealGlyph::Custom(bytes),
            None if link == kg_domain::Link::Acp => SealGlyph::Chat,
            None => SealGlyph::Terminal,
        },
    }
}

fn seal_name(
    agent: Option<(&'static str, &'static str)>,
    link: kg_domain::Link,
    provider: &str,
    cx: &App,
) -> String {
    if let Some((command, _)) = agent {
        kg_domain::program_label(command)
    } else {
        if let Some(name) = saved_program_name(provider, cx) {
            return name;
        }
        if link == kg_domain::Link::Acp {
            "Chat".to_owned()
        } else {
            "Terminal".to_owned()
        }
    }
}

fn saved_program_name(provider: &str, cx: &App) -> Option<String> {
    let workspace = kg_core::Workspace::try_global(cx)?;
    let programs = &workspace.read(cx).saved_programs();
    let mut names = programs
        .iter()
        .filter(|program| program.line.trim() == provider.trim())
        .map(|program| &program.name);
    match (names.next(), names.next()) {
        (Some(name), None) => Some(name.clone()),
        _ => None,
    }
}

pub(super) fn row_text(
    name: SharedString,
    detail: Option<SharedString>,
    name_id: Option<String>,
    suffix_id: Option<String>,
    cx: &App,
) -> impl IntoElement {
    let suffix = detail.clone();
    let name = div().flex_initial().min_w_0().text_ellipsis().child(name);
    let name = if let Some(id) = name_id {
        name.id(ElementId::Name(id.into()))
            .ui_container()
            .min_w(px(crate::design::geometry::shell::SIDEBAR_ROW_MIN_W))
            .into_any_element()
    } else {
        name.into_any_element()
    };
    h_flex()
        .flex_1()
        .min_w_0()
        .child(name)
        .when_some(detail, |line, detail| {
            let dot = div()
                .flex_none()
                .text_color(cx.theme().muted_foreground)
                .child("· ");
            let hint = div()
                .flex_1()
                .min_w(px(crate::design::geometry::shell::SIDEBAR_ROW_MIN_W))
                .text_ellipsis_start()
                .text_color(cx.theme().muted_foreground)
                .child(detail);
            match suffix_id {
                Some(id) => line.child(dot).child(
                    hint.id(ElementId::Name(id.into()))
                        .ui_container()
                        .aria_label(suffix.unwrap_or_default()),
                ),
                None => line.child(dot).child(hint),
            }
        })
}

// When no suffix tells same-named projects apart, the group gets none.
pub(in crate::kagan) fn parent_suffixes(projects: &[Project]) -> BTreeMap<ProjectId, String> {
    let mut groups: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (index, project) in projects.iter().enumerate() {
        groups.entry(project.name.as_str()).or_default().push(index);
    }
    let mut suffixes = BTreeMap::new();
    for indexes in groups.values() {
        if indexes.len() < 2 {
            continue;
        }
        let parents: Vec<Vec<String>> = indexes
            .iter()
            .map(|index| parent_parts(&projects[*index].path))
            .collect();
        let longest = parents.iter().map(Vec::len).max().unwrap_or(0);
        let Some(length) = (1..=longest).find(|length| {
            let mut seen = BTreeSet::new();
            parents.iter().all(|parts| {
                let suffix = suffix_of(parts, *length);
                !suffix.is_empty() && seen.insert(suffix)
            })
        }) else {
            continue;
        };
        for (index, parts) in indexes.iter().zip(parents) {
            suffixes.insert(projects[*index].id.clone(), suffix_of(&parts, length));
        }
    }
    suffixes
}

pub(super) fn parent_parts(path: &std::path::Path) -> Vec<String> {
    let mut parts: Vec<String> = path
        .components()
        .filter_map(|component| match component {
            Component::Normal(part) => Some(part.to_string_lossy().into_owned()),
            Component::Prefix(_)
            | Component::RootDir
            | Component::CurDir
            | Component::ParentDir => None,
        })
        .collect();
    parts.pop();
    parts
}

pub(super) fn suffix_of(parts: &[String], length: usize) -> String {
    if length == 0 || parts.len() < length {
        return String::new();
    }
    parts[parts.len() - length..].join("/")
}

pub(in crate::kagan) fn project_name(
    projects: &[Project],
    suffixes: &BTreeMap<ProjectId, String>,
    id: &ProjectId,
) -> String {
    let Some(project) = projects.iter().find(|project| &project.id == id) else {
        return id.0.clone();
    };
    match suffixes.get(id) {
        Some(suffix) => format!("{} · {suffix}", project.name),
        None => project.name.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::seal_glyph;
    use crate::design::Glyph as SealGlyph;

    #[test]
    fn a_thread_seal_prefers_the_saved_icon_over_chat_and_terminal() {
        let icon: std::sync::Arc<[u8]> = std::sync::Arc::from("<svg></svg>".as_bytes());
        assert!(matches!(
            seal_glyph(None, kg_domain::Link::Acp, Some(icon.clone())),
            SealGlyph::Custom(_)
        ));
        assert!(matches!(
            seal_glyph(None, kg_domain::Link::Acp, None),
            SealGlyph::Chat
        ));
        assert!(matches!(
            seal_glyph(None, kg_domain::Link::Terminal, None),
            SealGlyph::Terminal
        ));
        assert!(matches!(
            seal_glyph(
                Some(("claude", "agents/claude.svg")),
                kg_domain::Link::Acp,
                Some(icon)
            ),
            SealGlyph::Agent(_)
        ));
    }
}
