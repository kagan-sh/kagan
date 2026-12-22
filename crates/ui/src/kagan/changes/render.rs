use std::path::Path;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, Context, ElementId, Entity, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, WeakEntity,
    Window, div, px,
};
use kg_core::Workspace;
use kg_domain::{DiffFile, DiffScope, RepoNote, RepoWorktree};
use kg_kit::component::menu::{PopupMenu, PopupMenuItem};
use kg_kit::component::tooltip::Tooltip;
use kg_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use kg_kit::icons::IconName;

use crate::design::{
    Empty, IconButton, ROW_ONE_LINE, SpaceScale as _, SpaceStep, control_height, fixed, space,
};
use crate::kagan::Kagan;
use crate::kagan::changes::counts::{counts, kind, row_counts};
use crate::kagan::changes::state::{ActivateChange, FileRef, Section, note_color};
use crate::kagan::controls::{control, line, menu_popup};
use crate::theme::TypeScale as _;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

impl Kagan {
    pub(in crate::kagan) fn render_changes(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        if self.changes.thread().is_none() {
            return line(
                "changes-none",
                "Open a thread to see its changes.",
                cx.theme().muted_foreground,
                cx,
            )
            .into_any_element();
        }
        v_flex()
            .gap_sm(cx)
            .when(self.changes.repository, |body| {
                body.child(self.scope_row(window, cx))
            })
            .child(self.changes_body(window, cx))
            .into_any_element()
    }

    fn scope_row(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let kagan = cx.entity();
        let mut group = crate::design::Segmented::new("changes-scope", "Diff scope");
        for (scope, label, id) in [
            (
                DiffScope::Uncommitted,
                "Uncommitted",
                "changes-scope-uncommitted",
            ),
            (DiffScope::Branch, "Branch", "changes-scope-branch"),
        ] {
            let kagan = kagan.clone();
            group = group.segment(crate::design::Segment::new(
                id,
                label,
                self.changes.scope == scope,
                move |_, _, cx| {
                    kagan.update(cx, |this, cx| {
                        if this.set_scope(scope) {
                            this.load_changes(cx);
                        }
                    });
                },
            ));
        }
        group.render(window, cx)
    }

    fn changes_body(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let archived = self.changes.thread().is_some_and(|id| {
            Workspace::global(cx)
                .read(cx)
                .thread(id)
                .is_some_and(|thread| thread.read(cx).record().archived_at.is_some())
        });
        if archived {
            return line(
                "changes-archived",
                "This thread is archived.",
                cx.theme().muted_foreground,
                cx,
            )
            .into_any_element();
        }
        if let Some(error) = &self.changes.error {
            return line("changes-error", error.clone(), cx.theme().danger, cx).into_any_element();
        }
        if !self.changes.repository {
            return Empty::new(
                "changes-not-git",
                "Not a git folder.",
                "Kagan also looks one folder down. Add a git repository here or there to see changes.",
                IconName::FileDiff,
            )
            .into_any_element();
        }
        if self.changes.single {
            self.single_body(cx)
        } else {
            self.multi_body(window, cx)
        }
    }

    fn single_body(&self, cx: &mut Context<Self>) -> AnyElement {
        let files = self.changes.files(None);
        if files.is_empty() {
            let (title, line) = match self.changes.scope {
                DiffScope::Uncommitted => (
                    "No uncommitted changes in this worktree.",
                    "Edit a file to review it here.",
                ),
                DiffScope::Branch => (
                    "No changes on this branch.",
                    "Commit a change, or switch to Uncommitted to review edits.",
                ),
                DiffScope::Commit => (
                    "No changes in this commit.",
                    "Pick another commit to review.",
                ),
            };
            return Empty::new("changes-empty", title, line, IconName::FileDiff).into_any_element();
        }
        let section = &self.changes.sections[0];
        let added: u32 = files.iter().map(|file| file.added).sum();
        let removed: u32 = files.iter().map(|file| file.removed).sum();
        let summary = h_flex()
            .justify_between()
            .items_center()
            .child(
                h_flex()
                    .gap_sm(cx)
                    .child(
                        div()
                            .type_caption(cx)
                            .text_color(cx.theme().muted_foreground)
                            .child(crate::kagan::changes::counts::files_label(files.len())),
                    )
                    .child(counts(added, removed, cx)),
            )
            .child(
                crate::design::Button::secondary("changes-open-review", "Open review").on_click(
                    cx.listener(|this, _, window, cx| {
                        this.open_selected_review(window, cx);
                    }),
                ),
            );
        let rows: Vec<AnyElement> = files
            .iter()
            .map(|file| self.change_row(file, section, cx))
            .collect();
        v_flex()
            .gap(px(space(SpaceStep::Xs, cx)))
            .child(summary)
            .children(rows)
            .into_any_element()
    }

    fn multi_body(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let changed: Vec<&Section> = self
            .changes
            .sections
            .iter()
            .filter(|section| !section.files.is_empty() || section.note.is_some())
            .collect();
        let clean: Vec<String> = self
            .changes
            .sections
            .iter()
            .filter(|section| section.files.is_empty() && section.note.is_none())
            .map(|section| section.name.clone())
            .collect();
        let mut column = v_flex().gap(px(space(SpaceStep::Md, cx)));
        for section in changed {
            let folded = self.changes.is_folded(&section.name);
            let menu = self
                .changes
                .menu
                .as_ref()
                .filter(|(repo, ..)| repo == &section.name)
                .map(|(_, menu, _)| menu.clone());
            let mut block = v_flex()
                .gap(px(space(SpaceStep::Xs, cx)))
                .child(section_header(section, folded, menu, window, cx));
            if !folded {
                if let Some(note) = &section.note {
                    block = block.child(repo_note_line(&section.name, note, cx));
                } else {
                    for file in &section.files {
                        block = block.child(self.change_row(file, section, cx));
                    }
                }
            }
            column = column.child(block);
        }
        if !clean.is_empty() {
            column = column.child(self.clean_line(&clean, window, cx));
        }
        column.into_any_element()
    }

    fn clean_line(
        &self,
        names: &[String],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let full = clean_text(names);
        let width = f32::from(self.layout.right_width)
            - 2. * space(SpaceStep::Sm, cx)
            - fixed::SCROLL_GUTTER;
        let width = width.max(space(SpaceStep::Xl, cx));
        let (visible, truncated) = cut_clean(names, width, window, cx);
        let tip = full.clone();
        div()
            .id("changes-repos-clean")
            .ui_observe_as(Facts::label("Repositories without changes", full))
            .min_w_0()
            .type_caption(cx)
            .text_color(cx.theme().muted_foreground)
            .text_ellipsis()
            .child(visible)
            .when(truncated, |text| {
                text.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            })
            .into_any_element()
    }

    fn change_row(&self, file: &DiffFile, section: &Section, cx: &mut Context<Self>) -> AnyElement {
        let repo = (!self.changes.single).then(|| section.name.clone());
        let target = FileRef {
            repo,
            worktree: section.worktree.clone(),
            path: file.path.clone(),
        };
        let key = target.key();
        let selected = self.changes.selected.as_deref() == Some(key.as_str());
        let focus = self
            .changes
            .focus
            .get(&key)
            .cloned()
            .unwrap_or_else(|| cx.focus_handle().tab_stop(true));
        let (opened, activated) = (target.clone(), target);
        div()
            .id(ElementId::Name(target_id(&opened)))
            .ui_observe_as(Facts {
                hint: None,
                role: gpui::Role::ListBoxOption,
                name: file.path.clone().into(),
                value: row_counts(file),
                disabled: false,
                selected: Some(selected),
                focus: Some(focus.clone()),
            })
            .track_focus(&focus)
            .tab_stop(true)
            .key_context("ChangeRow")
            .on_action(cx.listener(move |this, _: &ActivateChange, window, cx| {
                this.open_review(activated.clone(), window, cx);
            }))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_review(opened.clone(), window, cx);
            }))
            .h(px(ROW_ONE_LINE))
            .px_sm(cx)
            .gap_sm(cx)
            .flex()
            .items_center()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(gpui::transparent_black())
            .type_body(cx)
            .when(selected, |row| row.bg(cx.theme().list_active))
            .hover(|row| row.bg(cx.theme().list_hover))
            .focus(|row| row.border_color(cx.theme().ring))
            .tooltip({
                let path = file.path.clone();
                move |window, cx| Tooltip::new(path.clone()).build(window, cx)
            })
            .child(
                div()
                    .w(px(fixed::KIND_COLUMN))
                    .type_caption(cx)
                    .font_family(cx.theme().mono_font_family.clone())
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(cx.theme().muted_foreground)
                    .child(kind(file.status)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_ellipsis()
                    .child(file.path.clone()),
            )
            .child(counts(file.added, file.removed, cx))
            .into_any_element()
    }
}

fn repo_note_line(repo: &str, note: &RepoNote, cx: &App) -> AnyElement {
    let text = note.to_string();
    let tip = text.clone();
    div()
        .id(ElementId::Name(format!("changes-repo-error-{repo}").into()))
        .ui_observe_as(Facts::label(text.clone(), text.clone()))
        .min_w_0()
        .type_body(cx)
        .text_color(note_color(note, cx))
        .child(text)
        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        .into_any_element()
}

fn section_header(
    section: &Section,
    folded: bool,
    menu: Option<Entity<PopupMenu>>,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) -> AnyElement {
    let name = section.name.clone();
    let toggle_id = format!("changes-repo-toggle-{name}");
    let button_id = format!("{toggle_id}-button");
    let action = if folded {
        format!("Unfold {name}")
    } else {
        format!("Fold {name}")
    };
    let icon = if folded {
        IconName::ChevronRight
    } else {
        IconName::ChevronDown
    };
    let focus = crate::design::tab_stop(window, cx, ElementId::Name(button_id.clone().into()));
    let toggle_name = name.clone();
    let chevron = control(
        toggle_id.clone(),
        Facts {
            focus: Some(focus.clone()),
            ..Facts::button(action.clone())
        },
        IconButton::new(button_id, icon, action.clone())
            .tooltip(action)
            .focus(&focus)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.toggle_repo_fold(toggle_name.clone(), cx);
            })),
    );
    let menu_name = name.clone();
    let chip = worktree_chip(section, menu, cx);
    let counts_text = stats_text(section.added, section.removed, section.files.len());
    let stats_id = format!("changes-repo-stats-{name}");
    let files_tip = crate::kagan::changes::counts::files_label(section.files.len());
    let mut stats = h_flex()
        .id(ElementId::Name(stats_id.into()))
        .ui_observe_as(Facts::label(format!("Changes in {name}"), counts_text))
        .flex_none()
        .items_center()
        .gap(px(space(SpaceStep::Xs, cx)))
        .type_caption(cx)
        .font_family(cx.theme().mono_font_family.clone())
        .tooltip(move |window, cx| Tooltip::new(files_tip.clone()).build(window, cx));
    if section.added > 0 || section.removed > 0 {
        stats = stats
            .child(counts(section.added, section.removed, cx))
            .child(div().text_color(cx.theme().muted_foreground).child("·"));
    }
    stats = stats.child(
        div()
            .text_color(cx.theme().muted_foreground)
            .child(format!("{}", section.files.len())),
    );
    let mut row = h_flex()
        .id(ElementId::Name(format!("changes-repo-{menu_name}").into()))
        .ui_container()
        .items_center()
        .gap(px(space(SpaceStep::Xs, cx)))
        .h(px(control_height(cx)))
        .child(chevron)
        .child(
            div()
                .id(ElementId::Name(
                    format!("changes-repo-name-{menu_name}").into(),
                ))
                .ui_container()
                .min_w_0()
                .text_ellipsis()
                .whitespace_nowrap()
                .type_body(cx)
                .font_weight(FontWeight::SEMIBOLD)
                .child(menu_name.clone()),
        )
        .child(chip)
        .child(div().flex_1());
    if section.note.is_none() {
        row = row.child(stats);
    }
    row.into_any_element()
}

fn worktree_chip(
    section: &Section,
    menu: Option<Entity<PopupMenu>>,
    cx: &mut Context<Kagan>,
) -> AnyElement {
    let current = section
        .worktrees
        .iter()
        .find(|worktree| Some(&worktree.path) == section.worktree.as_ref())
        .or_else(|| section.worktrees.first());
    let branch = current
        .and_then(|worktree| worktree.branch.clone())
        .unwrap_or_else(|| "Detached".to_owned());
    let repo = section.name.clone();
    let content = h_flex()
        .items_center()
        .gap(px(space(SpaceStep::Xs, cx)))
        .min_w_0()
        .child(
            Icon::new(IconName::GitBranch)
                .xsmall()
                .text_color(cx.theme().muted_foreground),
        )
        .child(
            div()
                .min_w_0()
                .text_ellipsis()
                .whitespace_nowrap()
                .type_caption(cx)
                .child(branch.clone()),
        )
        .child(
            Icon::new(IconName::ChevronDown)
                .xsmall()
                .text_color(cx.theme().muted_foreground),
        );
    let button = crate::design::Button::secondary(
        format!("changes-worktree-{}", section.name),
        branch.clone(),
    )
    .accessible_name(format!("Worktree for {}: {branch}", section.name))
    .value(branch)
    .tooltip("Switch worktree")
    .pad_x(SpaceStep::Xs)
    .content(content)
    .on_click(cx.listener(move |this, _, window, cx| {
        this.open_worktree_menu(repo.clone(), window, cx);
    }));
    let name = section.name.clone();
    div()
        .relative()
        .flex_none()
        .child(button)
        .when_some(menu, |wrap, menu| {
            wrap.child(menu_popup(
                &menu,
                format!("changes-worktree-layer-{name}"),
                format!("changes-worktree-menu-{name}"),
                "Worktree",
            ))
        })
        .into_any_element()
}

pub(super) fn worktree_item(
    owner: WeakEntity<Kagan>,
    repo: &str,
    index: usize,
    worktree: &RepoWorktree,
    selected: Option<&Path>,
) -> PopupMenuItem {
    let id = format!("changes-worktree-{repo}-{index}");
    let branch = worktree
        .branch
        .clone()
        .unwrap_or_else(|| "Detached".to_owned());
    let full = worktree.path.display().to_string();
    let hint = crate::kagan::start::folder::short_path(&full);
    let on = selected == Some(worktree.path.as_path());
    let path = worktree.path.clone();
    let repo = repo.to_owned();
    PopupMenuItem::element(move |_, cx| {
        let hint_tip = full.clone();
        let hint_id = id.clone();
        let row = h_flex()
            .min_w_0()
            .w_full()
            .items_center()
            .gap(px(space(SpaceStep::Sm, cx)))
            .child(div().flex_none().type_body(cx).child(branch.clone()))
            .child(
                div()
                    .id(ElementId::Name(format!("{hint_id}-hint").into()))
                    .min_w_0()
                    .max_w(px(fixed::PROGRAM_MENU))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .type_caption(cx)
                    .text_color(cx.theme().muted_foreground)
                    .tooltip(move |window, cx| Tooltip::new(hint_tip.clone()).build(window, cx))
                    .child(hint.clone()),
            );
        control(
            ElementId::Name(id.clone().into()),
            Facts {
                role: gpui::Role::MenuItem,
                selected: Some(on),
                ..Facts::button(branch.clone())
            },
            row,
        )
    })
    .checked(on)
    .on_click(move |_, _, cx| {
        let repo = repo.clone();
        let path = path.clone();
        _ = owner.update(cx, |this, cx| {
            this.choose_worktree(repo, path, cx);
        });
    })
}

fn target_id(target: &FileRef) -> SharedString {
    target.element_id().into()
}

fn stats_text(added: u32, removed: u32, files: usize) -> String {
    let mut parts = Vec::new();
    if added > 0 {
        parts.push(format!("+{added}"));
    }
    if removed > 0 {
        parts.push(format!("−{removed}"));
    }
    if parts.is_empty() {
        format!("{files}")
    } else {
        format!("{} · {files}", parts.join(" "))
    }
}

fn clean_text(names: &[String]) -> String {
    let prefix = clean_prefix(names.len());
    format!("{prefix}{}", names.join(", "))
}

fn clean_prefix(count: usize) -> String {
    if count == 1 {
        "1 repo has no changes: ".to_owned()
    } else {
        format!("{count} repos have no changes: ")
    }
}

fn cut_clean(names: &[String], max_width: f32, window: &mut Window, cx: &App) -> (String, bool) {
    let full = clean_text(names);
    let size = crate::theme::type_caption(cx);
    let family = cx.theme().font_family.clone();
    let measure = |text: &str, window: &mut Window| {
        crate::design::text_width(text, &family, size, FontWeight::NORMAL, window)
    };
    if measure(&full, window) <= max_width {
        return (full, false);
    }
    let prefix = clean_prefix(names.len());
    let mut kept: Vec<&str> = Vec::new();
    for name in names {
        let mut trial = kept.clone();
        trial.push(name.as_str());
        let text = format!("{prefix}{}…", trial.join(", "));
        if measure(&text, window) <= max_width {
            kept = trial;
        } else {
            break;
        }
    }
    let visible = if kept.is_empty() {
        format!("{prefix}…")
    } else {
        format!("{prefix}{}…", kept.join(", "))
    };
    (visible, true)
}
