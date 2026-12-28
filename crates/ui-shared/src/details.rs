use gpui::{
    AnyElement, App, ClipboardItem, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, Styled as _, div, px,
};
use kg_domain::{EnvironmentProvider, GitDetails, ThreadDetails, ThreadRepo};
use kg_kit::component::{ActiveTheme as _, IconName, h_flex, v_flex};

use crate::design::IconButton;
use crate::theme::{SpaceStep, TypeScale as _, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

pub fn view(details: &ThreadDetails, cx: &App) -> AnyElement {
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
            None => line("details-not-git", "Not a git folder.", cx),
        })
        .into_any_element()
}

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
    div()
        .id("details-copy-folder")
        .ui_observe_as(Facts::button("Copy folder"))
        .child(
            IconButton::new("details-copy-folder-button", IconName::Copy, "Copy folder").on_click(
                move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(folder.clone()));
                },
            ),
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
                    .font_family(cx.theme().mono_font_family.clone())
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
        .child(fact("details-branch", "Branch", branch, cx))
        .child(fact("details-base", "Base branch", base_text(git), cx))
        .child(
            v_flex()
                .id("details-commits")
                .ui_container()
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
    let rows = repos.iter().map(|repo| {
        let branch = repo.branch.clone().unwrap_or_else(|| "Detached".to_owned());
        let full = format!("{} · {branch}", repo.name);
        h_flex()
            .id(SharedString::from(format!("details-repo-{}", repo.name)))
            .ui_observe_as(Facts::label(repo.name.clone(), full))
            .min_w_0()
            .items_center()
            .child(
                div()
                    .type_body(cx)
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(repo.name.clone()),
            )
            .child(div().flex_none().type_caption(cx).child("·"))
            .child(
                div()
                    .min_w_0()
                    .text_ellipsis()
                    .type_caption(cx)
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_color(cx.theme().muted_foreground)
                    .child(branch),
            )
    });
    v_flex()
        .id("details-repos")
        .ui_container()
        .children(rows)
        .into_any_element()
}

fn line(id: &'static str, text: &str, cx: &App) -> AnyElement {
    div()
        .id(id)
        .ui_container()
        .type_body(cx)
        .text_color(cx.theme().muted_foreground)
        .child(text.to_owned())
        .into_any_element()
}
