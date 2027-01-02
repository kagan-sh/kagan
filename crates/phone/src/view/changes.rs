use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled, div, px,
};
use kg_domain::{DiffFile, DiffFileView, DiffLineKind, DiffScope, DiffStatus, ThreadId};
use kg_kit::component::{ActiveTheme as _, IconName, h_flex, v_flex};
use kg_ui_shared::design::radius;
use kg_ui_shared::theme::{TypeScale as _, added, type_mono};
use kg_ui_shared::ui_observe::UiObserveExt as _;
use kg_ui_shared::ui_registry::Facts;

use super::host::PhoneHost;
use super::widgets::{
    PhoneExt as _, TAP, empty_state, field_error, filter_chip, icon, icon_action, loading_state,
};

pub(super) fn render_changes<H: PhoneHost>(
    host: &H,
    _id: &ThreadId,
    cx: &mut Context<H>,
) -> AnyElement {
    let diff = host.diff_state();
    let scope_bar = render_scope_bar(diff.scope, diff.wrap_lines, cx);
    let body = render_changes_body(diff, cx);
    v_flex()
        .id("phone-changes")
        .flex_1()
        .min_h_0()
        .child(scope_bar)
        .child(body)
        .into_any_element()
}

fn render_scope_bar<H: PhoneHost>(
    scope: DiffScope,
    wrap_lines: bool,
    cx: &mut Context<H>,
) -> AnyElement {
    h_flex()
        .id("phone-changes-scopes")
        .flex_none()
        .w_full()
        .px(px(16.0))
        .py(px(4.0))
        .gap(px(8.0))
        .items_center()
        .hair_b(cx)
        .child(
            filter_chip(
                "phone-diff-scope-uncommitted".into(),
                "Uncommitted".into(),
                scope == DiffScope::Uncommitted,
                false,
                cx,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.set_diff_scope(DiffScope::Uncommitted, cx);
            })),
        )
        .child(
            filter_chip(
                "phone-diff-scope-branch".into(),
                "Branch".into(),
                scope == DiffScope::Branch,
                false,
                cx,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.set_diff_scope(DiffScope::Branch, cx);
            })),
        )
        .child(div().grow())
        .child(
            filter_chip(
                "phone-diff-wrap-toggle".into(),
                "Wrap".into(),
                wrap_lines,
                false,
                cx,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.toggle_diff_wrap(cx);
            })),
        )
        .child(
            icon_action("phone-diff-refresh", IconName::RotateCw, "Refresh changes")
                .on_click(cx.listener(|this, _, _, cx| this.refresh_diffs(cx))),
        )
        .into_any_element()
}

fn render_changes_body<H: PhoneHost>(
    diff: &super::host::DiffViewState,
    cx: &mut Context<H>,
) -> AnyElement {
    if diff.loading_list && diff.list.is_none() {
        return loading_state(
            "phone-changes-loading",
            "Loading changes…",
            "Reading changed files from your host.",
            cx,
        );
    }
    if let Some(error) = &diff.list_error {
        return v_flex()
            .p(px(16.0))
            .gap(px(12.0))
            .child(field_error("phone-changes-error", error, cx))
            .into_any_element();
    }
    let Some(list) = &diff.list else {
        return empty_state(
            "phone-changes-idle",
            IconName::FileDiff,
            "No changes loaded",
            "Tap refresh to inspect modified files.",
            cx,
        );
    };
    if !list.repository {
        return empty_state(
            "phone-changes-not-repo",
            IconName::FileDiff,
            "Not a git repository",
            "This thread's folder does not track git changes.",
            cx,
        );
    }
    if list.files.is_empty() {
        return empty_state(
            "phone-changes-empty",
            IconName::CircleCheck,
            "No changes",
            match diff.scope {
                DiffScope::Uncommitted => "Working tree is clean.",
                DiffScope::Branch => "No branch edits compared to the base branch.",
                DiffScope::Commit => "No edits in this commit.",
            },
            cx,
        );
    }
    let summary = diff_summary(list);
    let selected = diff.selected_path.as_deref();
    let wrap_lines = diff.wrap_lines;
    let file_rows: Vec<AnyElement> = list
        .files
        .iter()
        .map(|file| {
            let is_selected = selected == Some(file.path.as_str());
            render_file_item(
                file,
                is_selected,
                is_selected && diff.loading_file,
                is_selected.then_some(diff.file_view.as_ref()).flatten(),
                is_selected.then_some(diff.file_error.as_deref()).flatten(),
                wrap_lines,
                cx,
            )
        })
        .collect();
    v_flex()
        .id("phone-changes-scroll")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .restrict_scroll_to_axis()
        .p(px(16.0))
        .pb(px(36.0))
        .gap(px(10.0))
        .child(div().cap_dim(cx).strong().child(summary))
        .children(file_rows)
        .into_any_element()
}

fn diff_summary(list: &kg_domain::DiffList) -> String {
    let noun = if list.files.len() == 1 {
        "file"
    } else {
        "files"
    };
    match &list.base {
        Some(base) => format!(
            "{} {noun} · +{} -{} · vs {base}",
            list.files.len(),
            list.added,
            list.removed
        ),
        None => format!(
            "{} {noun} · +{} -{}",
            list.files.len(),
            list.added,
            list.removed
        ),
    }
}

fn render_file_item<H: PhoneHost>(
    file: &DiffFile,
    selected: bool,
    loading_file: bool,
    file_view: Option<&DiffFileView>,
    file_error: Option<&str>,
    wrap_lines: bool,
    cx: &mut Context<H>,
) -> AnyElement {
    let header = render_file_header(file, selected, cx);
    let expanded =
        selected.then(|| render_file_body(loading_file, file_view, file_error, wrap_lines, cx));
    v_flex()
        .flex_none()
        .w_full()
        .rounded(px(radius(cx)))
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().muted)
        .overflow_hidden()
        .child(header)
        .when_some(expanded, |card, preview| {
            card.child(
                div()
                    .w_full()
                    .hair_t(cx)
                    .bg(cx.theme().background)
                    .child(preview),
            )
        })
        .into_any_element()
}

fn render_file_header<H: PhoneHost>(
    file: &DiffFile,
    selected: bool,
    cx: &mut Context<H>,
) -> AnyElement {
    let (badge_text, badge_color) = match file.status {
        DiffStatus::Added => ("A", added(cx)),
        DiffStatus::Modified => ("M", cx.theme().warning),
        DiffStatus::Deleted => ("D", cx.theme().danger),
        DiffStatus::Renamed => ("R", cx.theme().action),
    };
    let path_for_click = file.path.clone();
    let chevron = if selected {
        IconName::ChevronDown
    } else {
        IconName::ChevronRight
    };
    let accessible = format!(
        "{}, {}, +{} -{}",
        file.path, badge_text, file.added, file.removed
    );
    h_flex()
        .id(ElementId::Name(
            format!("phone-diff-file-{}", file.path).into(),
        ))
        .w_full()
        .min_h(px(TAP))
        .px(px(12.0))
        .py(px(8.0))
        .gap(px(8.0))
        .items_center()
        .cursor_pointer()
        .ui_observe_as(Facts {
            selected: Some(selected),
            ..Facts::button(accessible)
        })
        .on_click(cx.listener(move |this, _, _, cx| {
            this.select_diff_file(path_for_click.clone(), cx);
        }))
        .child(
            h_flex()
                .size(px(22.0))
                .flex_none()
                .items_center()
                .justify_center()
                .rounded(px(6.0))
                .bg(badge_color.opacity(0.16))
                .child(
                    div()
                        .type_caption(cx)
                        .strong()
                        .text_color(badge_color)
                        .child(badge_text),
                ),
        )
        .child(
            div()
                .grow()
                .font_family(cx.theme().mono_font_family.clone())
                .type_caption(cx)
                .ink(cx)
                .ellipsis()
                .child(file.path.clone()),
        )
        .when(file.added > 0, |row| {
            row.child(
                div()
                    .type_caption(cx)
                    .strong()
                    .text_color(added(cx))
                    .child(format!("+{}", file.added)),
            )
        })
        .when(file.removed > 0, |row| {
            row.child(
                div()
                    .type_caption(cx)
                    .strong()
                    .text_color(cx.theme().danger)
                    .child(format!("-{}", file.removed)),
            )
        })
        .child(icon(chevron, 14.0, cx.theme().muted_foreground))
        .into_any_element()
}

fn render_file_body(
    loading_file: bool,
    file_view: Option<&DiffFileView>,
    file_error: Option<&str>,
    wrap_lines: bool,
    cx: &App,
) -> AnyElement {
    if loading_file {
        return div()
            .p(px(12.0))
            .cap_dim(cx)
            .child("Loading diff…")
            .into_any_element();
    }
    if let Some(error) = file_error {
        return div()
            .p(px(12.0))
            .child(field_error("phone-diff-file-error", error, cx))
            .into_any_element();
    }
    if let Some(view) = file_view {
        return render_diff_preview(view, wrap_lines, cx);
    }
    div()
        .p(px(12.0))
        .cap_dim(cx)
        .child("Tap to load diff.")
        .into_any_element()
}

fn render_diff_line(
    line: &kg_domain::DiffLine,
    wrap_lines: bool,
    mono: &gpui::SharedString,
    mono_size: gpui::Pixels,
    cx: &App,
) -> AnyElement {
    let add_color = added(cx);
    let del_color = cx.theme().danger;
    let (prefix, tint, bg) = match line.kind {
        DiffLineKind::Add => ("+", add_color, Some(add_color.opacity(0.14))),
        DiffLineKind::Remove => ("-", del_color, Some(del_color.opacity(0.14))),
        DiffLineKind::Context => (" ", cx.theme().foreground, None),
    };
    let line_no = match line.kind {
        DiffLineKind::Remove => line.old,
        DiffLineKind::Add | DiffLineKind::Context => line.new.or(line.old),
    }
    .map_or_else(|| "   ".to_owned(), |n| format!("{n:>3}"));
    let text_cell = if wrap_lines {
        div()
            .flex_1()
            .min_w_0()
            .text_color(tint)
            .child(line.text.clone())
    } else {
        div()
            .whitespace_nowrap()
            .text_color(tint)
            .child(line.text.clone())
    };
    h_flex()
        .when(wrap_lines, Styled::w_full)
        .items_start()
        .px(px(8.0))
        .py(px(2.0))
        .gap(px(8.0))
        .font_family(mono.clone())
        .text_size(mono_size)
        .when_some(bg, gpui::Styled::bg)
        .child(div().flex_none().dim(cx).child(line_no))
        .child(div().flex_none().text_color(tint).strong().child(prefix))
        .child(text_cell)
        .into_any_element()
}

fn render_diff_preview(view: &DiffFileView, wrap_lines: bool, cx: &App) -> AnyElement {
    if view.binary {
        return div()
            .p(px(12.0))
            .cap_dim(cx)
            .child("Binary file changed.")
            .into_any_element();
    }
    if view.too_large {
        return div()
            .p(px(12.0))
            .cap_dim(cx)
            .child("Diff is too large to preview on phone.")
            .into_any_element();
    }
    if view.hunks.is_empty() {
        return div()
            .p(px(12.0))
            .cap_dim(cx)
            .child("No line-level hunks.")
            .into_any_element();
    }
    let mono = cx.theme().mono_font_family.clone();
    let mono_size = px(type_mono(cx));
    let mut lines_rendered = 0usize;
    let mut rows: Vec<AnyElement> = Vec::new();
    for hunk in &view.hunks {
        rows.push(
            div()
                .when(wrap_lines, Styled::w_full)
                .px(px(10.0))
                .py(px(4.0))
                .bg(cx.theme().muted)
                .font_family(mono.clone())
                .text_size(mono_size)
                .dim(cx)
                .child(format!("@@ -{} +{} @@", hunk.old_start, hunk.new_start))
                .into_any_element(),
        );
        for line in &hunk.lines {
            if lines_rendered >= 160 {
                break;
            }
            lines_rendered += 1;
            rows.push(render_diff_line(line, wrap_lines, &mono, mono_size, cx));
        }
    }
    if view.truncated || lines_rendered >= 160 {
        rows.push(
            div()
                .px(px(10.0))
                .py(px(6.0))
                .cap_dim(cx)
                .child("Diff preview truncated for mobile.")
                .into_any_element(),
        );
    }
    if wrap_lines {
        v_flex().w_full().children(rows).into_any_element()
    } else {
        div()
            .id(ElementId::Name(
                format!("phone-diff-scroll-{}", view.path).into(),
            ))
            .w_full()
            .overflow_x_scroll()
            .restrict_scroll_to_axis()
            .child(v_flex().min_w_full().children(rows))
            .into_any_element()
    }
}
