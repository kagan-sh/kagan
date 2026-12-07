use crate::theme::{SpaceStep, TypeScale as _, space};
use crate::ui_observe::UiObserveExt as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Action, AnyElement, App, Context, IntoElement, ParentElement as _, Role, SharedString,
    Styled as _, Window, div, px,
};
use gpui_kit::{InteractiveElement as _, StatefulInteractiveElement as _};

use super::{BranchPick, Branches, Reuse, StartFolder, base_label};
use crate::kagan::controls::{CONTROL_HEIGHT, SEGMENT_WIDTH, Selected, control, dispatch, hint};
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

// The field's own name, drawn even while the branches are still being read.
fn runs_in_caption(cx: &App) -> AnyElement {
    div()
        .id("folder-caption")
        .ui_container()
        .type_caption(cx)
        .text_color(cx.theme().muted_foreground)
        .aria_label("Runs in")
        .child("Runs in")
        .into_any_element()
}
impl Kagan {
    pub(super) fn render_folder(
        &self,
        kind: ProjectKind,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        if let Some(reuse) = &self.start.reuse {
            return Self::reuse_hint(reuse, cx);
        }
        if kind == ProjectKind::Personal {
            return hint("folder", "Runs in your Personal folder.", muted, cx);
        }
        let branches = match &self.start.branches {
            Branches::Loading => {
                return v_flex()
                    .gap(px(space(SpaceStep::Sm, cx)))
                    .items_start()
                    .child(runs_in_caption(cx))
                    .child(hint("folder", "Checking the folder…", muted, cx))
                    .into_any_element();
            }
            Branches::Failed(message) => {
                return v_flex()
                    .gap_2()
                    .items_start()
                    .child(hint(
                        "folder",
                        format!("Couldn’t read the git branches: {message}"),
                        muted,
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
                    .into_any_element();
            }
            Branches::Loaded(branches) => branches,
        };
        if branches.head.is_none() {
            return hint(
                "folder",
                "No git commit to start a worktree from, so the thread runs in the folder itself.",
                muted,
                cx,
            );
        }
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
        v_flex()
            .gap_2()
            .items_start()
            .child(runs_in_caption(cx))
            .child(self.folder_toggles(chosen, window, cx))
            .child(self.branch_control(branches, cx))
            .child(where_hint)
            .into_any_element()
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

    // The folder of the ended thread is the only choice, so one line says where the run writes.
    fn reuse_hint(reuse: &Reuse, cx: &App) -> AnyElement {
        let text = format!("Runs in {}. Changes land there.", reuse.name);
        let tip = reuse.shown.clone();
        div()
            .id("reuse-hint")
            .ui_container()
            .type_caption(cx)
            .text_color(cx.theme().muted_foreground)
            .aria_label(text.clone())
            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            .child(text)
            .into_any_element()
    }

    // The two segments are one row. The row takes the ring when either segment has keyboard focus.
    pub(super) fn folder_toggles(
        &self,
        chosen: Option<StartFolder>,
        window: &Window,
        cx: &App,
    ) -> AnyElement {
        let starting = self.start.starting;
        let focus = self.start.segments_focus.clone();
        let muted = cx.theme().muted_foreground;
        // The Project folder half names the branch the agent will write to.
        let branch = match &self.start.branches {
            Branches::Loaded(list) => list.current.clone().map(SharedString::from),
            Branches::Loading | Branches::Failed(_) => None,
        };
        // Keyboard only, as GPUI's focus_visible: a mouse click moves focus but draws no ring.
        let focused = window.last_input_was_keyboard()
            && focus
                .as_ref()
                .is_some_and(|focus| focus.contains_focused(window, cx));
        let toggle = |id: &'static str,
                      button: &'static str,
                      label: &'static str,
                      detail: Option<SharedString>,
                      folder: StartFolder,
                      action: Box<dyn Action>| {
            let on = chosen == Some(folder);
            let selected = if on { Selected::Yes } else { Selected::No };
            let name: SharedString = match &detail {
                Some(detail) => format!("{label} · {detail}").into(),
                None => label.into(),
            };
            crate::kagan::controls::segment(button, selected, cx)
                .type_body(cx)
                .h_full()
                .min_w(px(SEGMENT_WIDTH))
                .flex_1()
                .disabled(starting)
                .tooltip(name.clone())
                .child(control(
                    id,
                    Facts {
                        role: Role::RadioButton,
                        disabled: starting,
                        selected: Some(on),
                        ..Facts::button(name)
                    },
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .items_center()
                        .justify_center()
                        .gap_1()
                        .child(div().flex_shrink_0().type_body(cx).child(label))
                        .children(detail.map(|detail| {
                            div()
                                .min_w_0()
                                .text_ellipsis()
                                .type_caption(cx)
                                .text_color(muted)
                                .child(format!("· {detail}"))
                        })),
                ))
                .on_click(move |_, window, cx| window.dispatch_action(action.boxed_clone(), cx))
        };
        let row = crate::kagan::controls::segments(cx)
            .id("folder-segments")
            .w_full()
            .h(px(CONTROL_HEIGHT))
            .when_some(focus.clone(), |row, focus| {
                row.track_focus(&focus).tab_stop(false)
            })
            .when(focused, |row| row.border_color(cx.theme().ring))
            .child(toggle(
                "folder-project",
                "folder-project-button",
                "Project folder",
                branch,
                StartFolder::Project,
                Box::new(UseProjectFolder),
            ))
            .child(toggle(
                "folder-worktree",
                "folder-worktree-button",
                "New worktree",
                None,
                StartFolder::Worktree,
                Box::new(UseWorktreeFolder),
            ));
        match focus {
            Some(focus) => row
                .ui_report_as(Facts {
                    role: Role::RadioGroup,
                    focus: Some(focus),
                    ..Facts::button("Runs in")
                })
                .into_any_element(),
            None => row.into_any_element(),
        }
    }
}
