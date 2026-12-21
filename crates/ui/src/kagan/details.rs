use crate::theme::{SpaceStep, TypeScale as _, space};
use gpui::{
    AnyElement, App, ClipboardItem, Context, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Role, SharedString, Styled as _, Task, Window, div, px,
};
use kg_core::Workspace;
use kg_domain::{
    EnvironmentProvider, GitDetails, Op, OpResult, ThreadDetails, ThreadOp, ThreadRepo,
};
use kg_kit::component::{ActiveTheme as _, IconName, h_flex, v_flex};

use super::Kagan;
use super::ThreadKey;
use super::changes::line;
use super::controls::control;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

pub(super) struct Details {
    key: Option<ThreadKey>,
    read: Option<Result<ThreadDetails, String>>,
    loading: bool,
    reload: bool,
    load: Task<()>,
}

impl Default for Details {
    fn default() -> Self {
        Self {
            key: None,
            read: None,
            loading: false,
            reload: false,
            load: Task::ready(()),
        }
    }
}

impl Details {
    fn load(&mut self, key: Option<ThreadKey>, cx: &mut Context<Self>) {
        let Some(key) = key else {
            if self.key.is_some() || self.read.is_some() {
                *self = Self::default();
                cx.notify();
            }
            return;
        };
        if self.key.as_ref() != Some(&key) {
            self.key = Some(key.clone());
            self.read = None;
        }
        if self.loading {
            self.reload = true;
            return;
        }
        self.loading = true;
        let op = Op::Thread(ThreadOp::Details {
            id: key.thread.clone(),
        });
        let read = match crate::HostClient::try_global(cx) {
            Some(client) => client.dispatch(op, cx),
            None => Workspace::dispatch(op, cx),
        };
        self.load = cx.spawn(async move |this, cx| {
            let read = read.await;
            _ = this.update(cx, |this, cx| {
                this.loading = false;
                let mut changed = false;
                if this.key.as_ref() == Some(&key) {
                    let next = Some(match read {
                        Ok(OpResult::Details(details)) => Ok(details),
                        Ok(_) => Err("Could not read the details.".to_owned()),
                        Err(error) => Err(format!("Could not read the details: {error}")),
                    });
                    if this.read != next {
                        this.read = next;
                        changed = true;
                    }
                }
                if std::mem::take(&mut this.reload) {
                    let key = this.key.clone();
                    this.load(key, cx);
                }
                if changed {
                    cx.notify();
                }
            });
        });
    }

    #[cfg(all(test, unix))]
    fn branch(&self) -> Option<String> {
        let details = self.read.as_ref()?.as_ref().ok()?;
        Some(
            details
                .git
                .as_ref()?
                .branch
                .clone()
                .unwrap_or_else(|| "Detached".to_owned()),
        )
    }
}

impl Render for Details {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        match &self.read {
            None => line("details-loading", "Reading…", muted, cx).into_any_element(),
            Some(Err(error)) => {
                line("details-error", error.clone(), cx.theme().danger, cx).into_any_element()
            }
            Some(Ok(details)) => {
                let folder = details.folder.display().to_string();
                let kind = match details.environment {
                    EnvironmentProvider::Project => "Project folder",
                    EnvironmentProvider::Worktree => "Worktree",
                    EnvironmentProvider::Personal => "Personal folder",
                };
                v_flex()
                    .gap(px(space(SpaceStep::Sm, cx)))
                    .child(
                        h_flex()
                            .gap(px(space(SpaceStep::Xs, cx)))
                            .items_end()
                            .child(div().flex_1().min_w_0().child(fact(
                                "details-folder",
                                "Folder",
                                folder.clone(),
                                cx,
                            )))
                            .child(copy_folder(folder)),
                    )
                    .child(fact("details-environment", "Environment", kind.into(), cx))
                    .child(fact(
                        "details-program",
                        "Program",
                        details.program.clone(),
                        cx,
                    ))
                    .child(match &details.git {
                        Some(git) => git_facts(git, cx),
                        None if !details.repos.is_empty() => repo_rows(&details.repos, cx),
                        None => line("details-not-git", "Not a git folder.", muted, cx)
                            .into_any_element(),
                    })
                    .into_any_element()
            }
        }
    }
}

impl Kagan {
    #[cfg(all(test, unix))]
    pub(crate) fn details_branch_for_test(&self, cx: &App) -> Option<String> {
        self.details.read(cx).branch()
    }

    pub(super) fn load_details(&mut self, cx: &mut Context<Self>) {
        let key = self.shown_key(cx);
        self.details.update(cx, |details, cx| details.load(key, cx));
    }
}

// `kg ui` reads the value from the element's facts.
fn fact(id: &'static str, label: &'static str, value: String, cx: &App) -> AnyElement {
    v_flex()
        .id(id)
        .ui_observe_as(Facts {
            role: Role::Label,
            value: Some(value.clone().into()),
            ..Facts::button(label)
        })
        .min_w_0()
        .child(
            div()
                .type_caption(cx)
                .font_family(cx.theme().mono_font_family.clone())
                .text_color(cx.theme().muted_foreground)
                .child(label),
        )
        .child(div().type_body(cx).min_w_0().child(value))
        .into_any_element()
}

fn copy_folder(folder: String) -> impl IntoElement {
    control(
        "details-copy-folder",
        Facts::button("Copy folder"),
        crate::design::IconButton::new("details-copy-folder-button", IconName::Copy, "Copy folder")
            .on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(folder.clone()));
            }),
    )
}

fn base_text(git: &GitDetails) -> String {
    let Some(base) = &git.base else {
        return "None".to_owned();
    };
    match (base.ahead, base.behind) {
        (0, 0) => format!("{} · up to date", base.name),
        (ahead, 0) => format!("{} · {ahead} ahead", base.name),
        (0, behind) => format!("{} · {behind} behind", base.name),
        (ahead, behind) => format!("{} · {ahead} ahead, {behind} behind", base.name),
    }
}

fn git_facts(git: &GitDetails, cx: &App) -> AnyElement {
    let branch = git.branch.clone().unwrap_or_else(|| "Detached".to_owned());
    let mono = cx.theme().mono_font_family.clone();
    let commits = git.commits.iter().map(|commit| {
        let label = format!("{} {}", commit.rev, commit.summary);
        h_flex()
            .id(SharedString::from(format!("details-commit-{}", commit.rev)))
            .ui_observe_as(Facts {
                role: Role::Label,
                value: Some(label.clone().into()),
                ..Facts::button(label)
            })
            .gap(px(space(SpaceStep::Sm, cx)))
            .min_w_0()
            .type_caption(cx)
            .child(
                div()
                    .flex_none()
                    .font_family(mono.clone())
                    .text_color(cx.theme().muted_foreground)
                    .child(commit.rev.clone()),
            )
            .child(
                div()
                    .min_w_0()
                    .text_ellipsis()
                    .child(commit.summary.clone()),
            )
    });
    v_flex()
        .gap(px(space(SpaceStep::Sm, cx)))
        .child(fact("details-branch", "Branch", branch, cx))
        .child(fact("details-base", "Base branch", base_text(git), cx))
        .child(
            v_flex()
                .id("details-commits")
                .ui_container()
                .gap(px(space(SpaceStep::Xs, cx)))
                .child(
                    div()
                        .type_caption(cx)
                        .font_family(cx.theme().mono_font_family.clone())
                        .text_color(cx.theme().muted_foreground)
                        .child("Last commits"),
                )
                .children(commits),
        )
        .into_any_element()
}

fn repo_rows(repos: &[ThreadRepo], cx: &App) -> AnyElement {
    let mono = cx.theme().mono_font_family.clone();
    let muted = cx.theme().muted_foreground;
    let rows = repos.iter().map(|repo| {
        let branch = repo.branch.clone().unwrap_or_else(|| "Detached".to_owned());
        let full = format!("{} · {branch}", repo.name);
        h_flex()
            .id(SharedString::from(format!("details-repo-{}", repo.name)))
            .ui_observe_as(Facts::label(repo.name.clone(), full))
            .gap(px(space(SpaceStep::Xs, cx)))
            .min_w_0()
            .items_center()
            .child(
                div()
                    .type_body(cx)
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(repo.name.clone()),
            )
            .child(
                div()
                    .flex_none()
                    .type_caption(cx)
                    .text_color(muted)
                    .child("·"),
            )
            .child(
                div()
                    .min_w_0()
                    .text_ellipsis()
                    .type_caption(cx)
                    .font_family(mono.clone())
                    .text_color(muted)
                    .child(branch),
            )
    });
    v_flex()
        .id("details-repos")
        .ui_container()
        .gap(px(space(SpaceStep::Sm, cx)))
        .children(rows)
        .into_any_element()
}
