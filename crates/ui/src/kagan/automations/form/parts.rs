//! The form's menus and the words it reads its fields with.

use gpui_kit::component::menu::PopupMenu;
use gpui_kit::{Context, Window};
use kg_domain::{
    AutomationTime, Clock, EnvironmentId, INTERVAL_MAX, Link, OptionChoice, Project, ProjectId,
    ProjectKind, Timestamp, acp_command, program_label,
};

use super::super::Page;
use super::{Folder, Kind};
use crate::kagan::controls::choice_item;

// Each menu picks into its own field, so each one is named for it rather than for the shape of a
// row it draws.
pub(super) fn link_menu(
    cx: &mut Context<Page>,
    current: Link,
) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static {
    let page = cx.entity().downgrade();
    move |menu, _, _| {
        [("Chat", Link::Acp), ("Terminal", Link::Terminal)]
            .into_iter()
            .fold(menu, |menu, (label, link)| {
                let page = page.clone();
                menu.item(
                    choice_item(
                        format!("automation-link-{label}"),
                        label.to_owned(),
                        link == current,
                    )
                    .on_click(move |_, _, cx| {
                        _ = page.update(cx, |page, cx| {
                            if let Some(form) = &mut page.form {
                                form.link = link;
                            }
                            cx.notify();
                        });
                    }),
                )
            })
    }
}

pub(super) fn kind_menu(
    cx: &mut Context<Page>,
    current: Kind,
) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static {
    let page = cx.entity().downgrade();
    move |menu, _, _| {
        [
            ("Every N minutes", Kind::Every),
            ("Every day at a time", Kind::Daily),
            ("Every weekday at a time", Kind::Weekdays),
            ("Cron expression", Kind::Cron),
            ("Once, in N minutes", Kind::Once),
        ]
        .into_iter()
        .fold(menu, |menu, (label, kind)| {
            let page = page.clone();
            menu.item(
                choice_item(
                    format!("automation-when-{label}"),
                    label.to_owned(),
                    kind == current,
                )
                .on_click(move |_, window, cx| {
                    _ = page.update(cx, |page, cx| {
                        if let Some(form) = &mut page.form {
                            form.set_kind(kind, window, cx);
                        }
                        cx.notify();
                    });
                }),
            )
        })
    }
}

pub(super) fn folder_menu(
    cx: &mut Context<Page>,
    current: Folder,
    thread: Option<EnvironmentId>,
    kind: ProjectKind,
) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static {
    let page = cx.entity().downgrade();
    let thread = thread.map(|id| (Folder::Thread(id), "This thread's folder"));
    move |menu, _, _| {
        let choices = [
            (Folder::Project, "Project folder"),
            (Folder::Worktree, "New worktree"),
            (Folder::Personal, "Personal folder"),
        ]
        .into_iter()
        .filter(|(folder, _)| *folder != Folder::Worktree || kind != ProjectKind::Personal)
        .filter(|(folder, _)| *folder != Folder::Personal || kind == ProjectKind::Personal)
        .chain(thread.clone());
        choices.fold(menu.scrollable(true), |menu, (folder, label)| {
            let page = page.clone();
            menu.item(
                choice_item(
                    format!("automation-folder-{label}"),
                    label.to_owned(),
                    folder == current,
                )
                .on_click(move |_, _, cx| {
                    _ = page.update(cx, |page, cx| {
                        if let Some(form) = &mut page.form {
                            form.folder = folder.clone();
                        }
                        cx.notify();
                    });
                }),
            )
        })
    }
}

pub(super) fn project_menu(
    cx: &mut Context<Page>,
    projects: &[Project],
    current: ProjectId,
) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static {
    let page = cx.entity().downgrade();
    let projects = projects.to_vec();
    move |menu, _, _| {
        let projects = projects.clone();
        projects
            .iter()
            .fold(menu.scrollable(true), |menu, project| {
                let page = page.clone();
                let id = project.id.clone();
                let chosen = id.clone();
                let selected = id == current;
                let label = project_name(&projects, &id);
                menu.item(
                    choice_item(format!("automation-project-{id}"), label, selected).on_click(
                        move |_, _, cx| {
                            _ = page.update(cx, |page, cx| {
                                if let Some(form) = &mut page.form {
                                    form.project = chosen.clone();
                                }
                                cx.notify();
                            });
                        },
                    ),
                )
            })
    }
}

pub(super) fn minutes(text: &str) -> Result<u16, String> {
    let value: u16 = text
        .trim()
        .parse()
        .map_err(|_| "minutes must be a whole number from 1 to 1440".to_owned())?;
    if (1..=kg_domain::INTERVAL_MAX).contains(&value) {
        Ok(value)
    } else {
        Err("minutes must be a whole number from 1 to 1440".into())
    }
}

pub(super) fn clock(text: &str) -> Result<Clock, String> {
    text.trim().parse()
}

pub(super) fn parse_options(text: &str) -> Result<Vec<OptionChoice>, String> {
    text.split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(|part| {
            let (id, value) = part
                .split_once('=')
                .ok_or_else(|| "an option is id=value, such as model=opus".to_owned())?;
            let (id, value) = (id.trim(), value.trim());
            if id.is_empty() || value.is_empty() {
                return Err("an option is id=value, such as model=opus".into());
            }
            Ok(OptionChoice {
                id: id.to_owned(),
                value: value.to_owned(),
            })
        })
        .collect()
}

pub(super) fn default_link(program: &str) -> Link {
    if acp_command(program.trim()).is_some() {
        Link::Acp
    } else {
        Link::Terminal
    }
}

pub(super) fn when_label(kind: Kind) -> &'static str {
    match kind {
        Kind::Every | Kind::Once => "Minutes",
        Kind::Daily | Kind::Weekdays => "Time, HH:MM",
        Kind::Cron => "Expression",
    }
}

pub(in crate::kagan) fn project_name(projects: &[Project], id: &ProjectId) -> String {
    let Some(project) = projects.iter().find(|project| &project.id == id) else {
        return id.0.clone();
    };
    match crate::kagan::sidebar::parent_suffixes(projects).remove(id) {
        Some(suffix) => format!("{} · {suffix}", project.name),
        None => project.name.clone(),
    }
}

pub(super) fn program_options(programs: &[String]) -> String {
    let shown = programs
        .iter()
        .take(3)
        .map(|program| program_label(program))
        .collect::<Vec<_>>()
        .join(", ");
    match programs.len().saturating_sub(3) {
        0 => shown,
        more => format!("{shown} and {more} more"),
    }
}

pub(super) fn time_choice(time: &AutomationTime, now: Timestamp) -> (Kind, String) {
    match time {
        AutomationTime::Every { minutes } => (Kind::Every, minutes.to_string()),
        AutomationTime::Daily { hour, minute } => (
            Kind::Daily,
            Clock {
                hour: *hour,
                minute: *minute,
            }
            .to_string(),
        ),
        AutomationTime::Weekdays { hour, minute } => (
            Kind::Weekdays,
            Clock {
                hour: *hour,
                minute: *minute,
            }
            .to_string(),
        ),
        AutomationTime::Cron { expression } => (Kind::Cron, expression.clone()),
        AutomationTime::Once { at } => {
            // How long is left, so leaving the field alone keeps the stored instant exactly.
            let left = (at.0 - now.0).max(0);
            let minutes = (left + 59_999) / 60_000;
            (
                Kind::Once,
                minutes.clamp(1, i64::from(INTERVAL_MAX)).to_string(),
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::program_options;

    #[test]
    fn the_installed_line_names_the_programs_it_hides() {
        let programs = ["a", "b", "c", "d", "e"].map(str::to_owned);
        assert_eq!(program_options(&programs), "a, b, c and 2 more");
        assert_eq!(program_options(&programs[..2]), "a, b");
    }
}
