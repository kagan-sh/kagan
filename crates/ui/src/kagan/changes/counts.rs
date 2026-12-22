use crate::{
    design::{SpaceStep, space},
    theme::{self, TypeScale as _},
};
use gpui::{
    App, IntoElement, ParentElement as _, SharedString, Styled as _, div,
    prelude::FluentBuilder as _, px,
};
use kg_domain::{DiffFile, DiffStatus};
use kg_kit::component::{ActiveTheme as _, h_flex};

pub(in crate::kagan) fn kind(status: DiffStatus) -> &'static str {
    match status {
        DiffStatus::Added => "A",
        DiffStatus::Modified => "M",
        DiffStatus::Deleted => "D",
        DiffStatus::Renamed => "R",
    }
}

fn count_text(count: u32, added: bool) -> String {
    if count == 0 {
        String::new()
    } else if added {
        format!("+{count}")
    } else {
        format!("−{count}")
    }
}

pub(in crate::kagan) fn files_label(count: usize) -> String {
    if count == 1 {
        "1 file".to_owned()
    } else {
        format!("{count} files")
    }
}

pub(in crate::kagan) fn counts(added: u32, removed: u32, cx: &App) -> impl IntoElement {
    h_flex()
        .gap(px(space(SpaceStep::Xs, cx)))
        .type_caption(cx)
        .font_family(cx.theme().mono_font_family.clone())
        .when(added > 0, |line| {
            line.child(
                div()
                    .text_color(theme::added(cx))
                    .child(format!("+{added}")),
            )
        })
        .when(removed > 0, |line| {
            line.child(
                div()
                    .text_color(cx.theme().danger)
                    .child(format!("−{removed}")),
            )
        })
}

pub(super) fn row_counts(file: &DiffFile) -> Option<SharedString> {
    let added = count_text(file.added, true);
    let removed = count_text(file.removed, false);
    match (added.is_empty(), removed.is_empty()) {
        (true, true) => None,
        (false, true) => Some(added.into()),
        (true, false) => Some(removed.into()),
        (false, false) => Some(format!("{added} {removed}").into()),
    }
}
