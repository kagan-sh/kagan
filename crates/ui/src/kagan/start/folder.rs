use crate::theme::{SpaceStep, TypeScale as _, space};
use crate::ui_observe::UiObserveExt as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, Context, IntoElement, ParentElement as _, SharedString, Styled as _, Window,
    div, px,
};
use gpui_kit::{InteractiveElement as _, StatefulInteractiveElement as _};

use super::{BranchPick, Branches, StartFolder, base_label};
use crate::kagan::controls::{CONTROL_HEIGHT, control, dispatch, hint};
use crate::kagan::{Kagan, RetryBranches, UseProjectFolder, UseWorktreeFolder};
use crate::ui_registry::Facts;
use kg_domain::{BranchList, ProjectKind};
use std::path::{Path, PathBuf};

pub(super) fn shown_path(path: &Path) -> String {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from);
    match home.and_then(|home| {
        path.strip_prefix(home)
            .ok()
            .map(|rest| Path::new("~").join(rest))
    }) {
        Some(short) => short.display().to_string(),
        None => path.display().to_string(),
    }
}

// A long path cut at a separator, keeping its last three segments. Home keeps its `~`, so the
// person can still see that the folder is theirs, and the full path is in the tooltip.
pub(crate) fn short_path(shown: &str) -> String {
    let sep = std::path::MAIN_SEPARATOR;
    let parts: Vec<&str> = shown
        .split(['/', '\\'])
        .filter(|part| !part.is_empty())
        .collect();
    let joiner = sep.to_string();
    if parts.first() == Some(&"~") {
        if parts.len() <= 4 {
            return shown.to_owned();
        }
        let keep = &parts[parts.len() - 3..];
        return format!("~{sep}…{sep}{}", keep.join(&joiner));
    }
    if parts.len() <= 3 {
        return shown.to_owned();
    }
    let keep = &parts[parts.len() - 3..];
    format!("…{sep}{}", keep.join(&joiner))
}

impl Kagan {
    // What the one sentence cannot say: a folder being read, the reason it could not be, or why
    // there is no worktree to offer.
    pub(super) fn folder_note(&self, kind: Option<ProjectKind>, cx: &App) -> Option<AnyElement> {
        if self.start.reuse.is_some() || kind != Some(ProjectKind::Standard) {
            return None;
        }
        let muted = cx.theme().muted_foreground;
        // The note explains the sentence above it, so its words share that sentence's spine.
        let note = |text: String, cx: &App| {
            h_flex()
                .w_full()
                .justify_center()
                .child(
                    div()
                        .id("folder")
                        .min_w_0()
                        .text_center()
                        .ui_container()
                        .aria_label(text.clone())
                        .type_caption(cx)
                        .text_color(muted)
                        .child(text),
                )
                .into_any_element()
        };
        match &self.start.branches {
            Branches::Failed(message) => Some(
                v_flex()
                    .gap_2()
                    .w_full()
                    .items_center()
                    .child(note(
                        format!("Couldn’t read the git branches: {message}"),
                        cx,
                    ))
                    .child(control(
                        "folder-retry",
                        Facts {
                            disabled: self.start.starting,
                            ..Facts::button("Retry")
                        },
                        Button::new("folder-retry-button")
                            .small()
                            .outline()
                            .label("Retry")
                            .disabled(self.start.starting)
                            .on_click(dispatch(RetryBranches)),
                    ))
                    .into_any_element(),
            ),
            Branches::Loaded(branches) if branches.head.is_none() => Some(note(
                "No git commit to start a worktree from, so the thread runs in the folder itself."
                    .to_owned(),
                cx,
            )),
            // The sentence already says the folder is being read.
            Branches::Loading | Branches::Loaded(_) => None,
        }
    }

    // Where the thread runs, when the folder is a choice: Runs in, Branch from, and where they write.
    pub(super) fn folder_controls(
        &self,
        kind: ProjectKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.start.reuse.is_some() || kind != ProjectKind::Standard {
            return None;
        }
        let Branches::Loaded(branches) = &self.start.branches else {
            return None;
        };
        branches.head.as_ref()?;
        let muted = cx.theme().muted_foreground;
        let chosen = self.chosen_folder();
        let where_hint = if chosen == Some(StartFolder::Worktree) {
            self.worktree_hint(branches, cx)
        } else {
            hint(
                "project-hint",
                "Changes land in the project folder.",
                muted,
                cx,
            )
        };
        let label = |id: &'static str, name: &'static str, cx: &App| {
            div()
                .id(id)
                .ui_container()
                .w(px(crate::design::FORM_LABEL))
                .flex_shrink_0()
                .type_caption(cx)
                .text_color(muted)
                .aria_label(name)
                .child(name)
        };
        let control = |child: AnyElement| div().flex_1().min_w_0().child(child);
        Some(
            v_flex()
                .w_full()
                .gap(px(space(SpaceStep::Sm, cx)))
                .items_start()
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .gap(px(space(SpaceStep::Md, cx)))
                        .child(label("folder-caption", "Runs in", cx))
                        .child(control(self.folder_toggles(chosen, window, cx))),
                )
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .gap(px(space(SpaceStep::Md, cx)))
                        .child(div().w(px(crate::design::FORM_LABEL)).flex_shrink_0())
                        .child(control(self.branch_control(branches, window, cx))),
                )
                .child(
                    div()
                        .pl(px(crate::design::FORM_LABEL + space(SpaceStep::Md, cx)))
                        .w_full()
                        .child(where_hint),
                )
                .into_any_element(),
        )
    }

    // One line, cut at a separator so no segment is split, with the full path in the tooltip.
    fn worktree_hint(&self, branches: &BranchList, cx: &App) -> AnyElement {
        let base = match &self.start.pick {
            BranchPick::Current => base_label(branches),
            BranchPick::Named(name) | BranchPick::NewFrom(name) => name.clone(),
        };
        let root = self.start.worktree_root.clone();
        let shown = short_path(&root);
        let text = format!("New folder on a branch from {base}, in {shown}");
        let tip = root;
        h_flex()
            .id("worktree-hint")
            .ui_container()
            .w_full()
            .min_w_0()
            .whitespace_nowrap()
            .type_caption(cx)
            .text_color(cx.theme().muted_foreground)
            .aria_label(text.clone())
            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            .child(
                div()
                    .flex_shrink_0()
                    .child(format!("New folder on a branch from {base}, in ")),
            )
            .child(
                div()
                    .id("worktree-root")
                    .min_w_0()
                    .text_ellipsis()
                    .child(shown),
            )
            .into_any_element()
    }

    // The two segments are one row, drawn by the shared segmented choice.
    pub(super) fn folder_toggles(
        &self,
        chosen: Option<StartFolder>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let starting = self.start.starting;
        // The Project folder half names the branch the agent will write to.
        let branch = match &self.start.branches {
            Branches::Loaded(list) => list.current.clone().map(SharedString::from),
            Branches::Loading | Branches::Failed(_) => None,
        };
        let project = crate::design::Segment::new(
            "folder-project",
            "Project folder",
            chosen == Some(StartFolder::Project),
            move |_, window, cx| {
                window.dispatch_action(Box::new(UseProjectFolder), cx);
            },
        )
        .disabled(starting);
        let project = match branch {
            Some(branch) => project.detail(branch),
            None => project,
        };
        crate::design::Segmented::new("folder-segments", "Runs in")
            .full_width()
            .height(CONTROL_HEIGHT)
            .segment(project)
            .segment(
                crate::design::Segment::new(
                    "folder-worktree",
                    "New worktree",
                    chosen == Some(StartFolder::Worktree),
                    move |_, window, cx| {
                        window.dispatch_action(Box::new(UseWorktreeFolder), cx);
                    },
                )
                .disabled(starting),
            )
            .render(window, cx)
    }
}
