use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, RenderOnce, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, WeakEntity, Window, div, px,
};
use kg_domain::Program;
use kg_kit::component::ActiveTheme as _;
use kg_kit::component::h_flex;
use kg_kit::component::tooltip::Tooltip;

use super::Picker;
use super::mark::program_mark;
use crate::design::ROW_ONE_LINE;
use crate::kagan::controls::program_key;
use crate::kagan::picker::list::version_of;
use crate::theme::fixed::{PROGRAM_DETAIL, PROGRAM_ROW_MARK, PROGRAM_ROW_SEAL};
use crate::theme::{SpaceStep, TypeScale as _, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;
use kg_domain::ProgramSource;

// One program in the searchable card: its mark in a small circle, its name, and its version or
// command in mono at the row's end.
#[derive(IntoElement)]
pub(super) struct ProgramRow {
    pub(super) program: Program,
    pub(super) selected: bool,
    pub(super) index: usize,
    pub(super) picker: WeakEntity<Picker>,
}

impl RenderOnce for ProgramRow {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let key = program_key(&self.program);
        let label = self.program.label.clone();
        let detail = seal_detail(&self.program);
        let spoken = if self.selected {
            format!("{label}, selected")
        } else {
            label.clone()
        };
        let tip = detail.as_ref().map_or_else(
            || label.clone(),
            |detail| format!("{label} · {}", detail.tip),
        );
        let value = detail
            .as_ref()
            .map(|detail| SharedString::from(detail.value.clone()));
        let picker = self.picker.clone();
        let index = self.index;
        h_flex()
            .id(format!("program-option-{key}"))
            .ui_observe_as(Facts {
                role: Role::ListBoxOption,
                selected: Some(self.selected),
                value,
                ..Facts::button(spoken)
            })
            .w_full()
            .h(px(ROW_ONE_LINE))
            .flex_shrink_0()
            .items_center()
            .gap(px(space(SpaceStep::Sm, cx)))
            .px(px(space(SpaceStep::Sm, cx)))
            .rounded(cx.theme().radius)
            .when(self.selected, |row| row.bg(cx.theme().secondary))
            .when(!self.selected, |row| {
                row.hover(|row| row.bg(cx.theme().list_hover))
            })
            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            .on_click(move |_, window, cx| {
                _ = picker.update(cx, |this, cx| this.pick_row(index, window, cx));
            })
            .child(
                div()
                    .flex_shrink_0()
                    .size(px(PROGRAM_ROW_SEAL))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .border_1()
                    .border_color(cx.theme().border)
                    .child(program_mark(
                        &self.program,
                        cx.theme().muted_foreground,
                        PROGRAM_ROW_MARK,
                        Some("option-"),
                        cx,
                    )),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .type_body(cx)
                    .child(label),
            )
            .children(row_detail(detail, cx))
    }
}

// The version or command that closes a row, in mono, where it never pushes the name out.
fn row_detail(detail: Option<Detail>, cx: &App) -> Option<AnyElement> {
    let detail = detail?;
    Some(
        div()
            .flex_shrink_1()
            .min_w_0()
            .max_w(px(PROGRAM_DETAIL))
            .whitespace_nowrap()
            .text_ellipsis()
            .type_caption(cx)
            .font(gpui::font(cx.theme().mono_font_family.clone()))
            .text_color(cx.theme().muted_foreground)
            .child(detail.value)
            .into_any_element(),
    )
}

pub(super) struct Detail {
    pub(super) value: String,
    pub(super) tip: String,
}

pub(super) fn seal_detail(program: &Program) -> Option<Detail> {
    match program.source {
        ProgramSource::Known => {
            let version = version_of(program);
            let value = version.shown?;
            let tip = version.full.unwrap_or_else(|| value.clone());
            Some(Detail { value, tip })
        }
        ProgramSource::Shell | ProgramSource::Saved => Some(Detail {
            value: program.command.clone(),
            tip: program.command.clone(),
        }),
    }
}
