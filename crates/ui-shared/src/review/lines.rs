use super::rows::ReviewRow;
use crate::design::{FOCUS_WIDTH, SpaceStep, alpha, fixed, geometry::review, space};
use crate::theme::{self, TypeScale as _};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, Pixels, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use kg_domain::{DiffLineKind, DiffSide};
use kg_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex};
use std::ops::Range;
use std::rc::Rc;
#[must_use]
pub fn row_height() -> gpui::Rems {
    gpui::rems(review::ROW_HEIGHT_REMS)
}
#[must_use]
pub fn gutter() -> Pixels {
    px(review::GUTTER_WIDTH)
}
#[must_use]
pub fn fold_key(lines: &[kg_domain::DiffLine]) -> Option<u32> {
    lines.first().and_then(|line| line.new.or(line.old))
}
#[must_use]
pub fn line_key(line: &kg_domain::DiffLine) -> Option<(DiffSide, u32)> {
    match line.kind {
        DiffLineKind::Remove => line.old.map(|number| (DiffSide::Old, number)),
        DiffLineKind::Add | DiffLineKind::Context => line.new.map(|number| (DiffSide::New, number)),
    }
}
#[must_use]
pub fn line_has_key(line: &kg_domain::DiffLine, side: DiffSide, number: u32) -> bool {
    line_key(line) == Some((side, number)) || (side == DiffSide::Old && line.old == Some(number))
}
#[must_use]
pub fn owns_comment(line: &kg_domain::DiffLine, side: DiffSide, number: u32) -> bool {
    line_key(line) == Some((side, number))
}
#[must_use]
pub fn line_keys(rows: &[ReviewRow]) -> Vec<(DiffSide, u32)> {
    rows.iter()
        .filter_map(|row| match row {
            ReviewRow::Line { line, .. } => line_key(line),
            ReviewRow::Fold { .. } => None,
        })
        .collect()
}
fn row_line_key(row: &ReviewRow) -> Option<(DiffSide, u32)> {
    match row {
        ReviewRow::Line { line, .. } => line_key(line),
        ReviewRow::Fold { .. } => None,
    }
}
#[must_use]
pub fn step_line(
    rows: &[ReviewRow],
    cursor: Option<(DiffSide, u32)>,
    forward: bool,
) -> Option<((DiffSide, u32), usize)> {
    let edge = || {
        if forward {
            rows.iter()
                .enumerate()
                .find_map(|(index, row)| row_line_key(row).map(|key| (key, index)))
        } else {
            rows.iter()
                .enumerate()
                .rev()
                .find_map(|(index, row)| row_line_key(row).map(|key| (key, index)))
        }
    };
    let Some(cursor) = cursor else {
        return edge();
    };
    let Some(at) = rows
        .iter()
        .position(|row| row_line_key(row) == Some(cursor))
    else {
        return edge();
    };
    let step = if forward {
        rows.iter()
            .enumerate()
            .skip(at + 1)
            .find_map(|(index, row)| row_line_key(row).map(|key| (key, index)))
    } else {
        rows.iter()
            .enumerate()
            .take(at)
            .rev()
            .find_map(|(index, row)| row_line_key(row).map(|key| (key, index)))
    };
    step.or(Some((cursor, at)))
}
#[must_use]
pub fn line_width(text: &str, cx: &App) -> Pixels {
    gpui::px(theme::mono_width(
        theme::mono_columns(text).saturating_add(8),
        cx,
    ))
}
#[must_use]
pub fn line_fade(width: Pixels, edge: Pixels, cx: &App) -> Option<AnyElement> {
    let fade = px(review::LINE_FADE_WIDTH);
    (edge > fade && width > edge).then(|| {
        div()
            .absolute()
            .top_0()
            .left(edge - fade)
            .w(fade)
            .h(row_height())
            .bg(gpui::linear_gradient(
                90.,
                gpui::linear_color_stop(cx.theme().background.opacity(0.), 0.),
                gpui::linear_color_stop(cx.theme().background, 1.),
            ))
            .into_any_element()
    })
}
fn styled_line(
    text: &str,
    changed: Option<&Range<usize>>,
    tint: Option<gpui::Hsla>,
) -> gpui::StyledText {
    let highlight = match (changed, tint) {
        (Some(range), Some(tint))
            if range.end <= text.len()
                && range.start < range.end
                && text.is_char_boundary(range.start)
                && text.is_char_boundary(range.end)
                && text
                    .get(range.clone())
                    .is_some_and(|word| !word.trim().is_empty()) =>
        {
            Some((
                range.clone(),
                gpui::HighlightStyle {
                    background_color: Some(tint.opacity(alpha::WORD_TINT)),
                    ..Default::default()
                },
            ))
        }
        _ => None,
    };
    let styled = gpui::StyledText::new(text.to_owned());
    match highlight {
        Some(highlight) => styled.with_highlights([highlight]),
        None => styled,
    }
}
fn painted_line(styled: gpui::StyledText, wrap: bool, cx: &App) -> AnyElement {
    div()
        .pl(px(space(SpaceStep::Xs, cx)))
        .when(wrap, |line| line.flex_1().min_w_0().whitespace_normal())
        .when(!wrap, |line| line.flex_shrink_0().whitespace_nowrap())
        .child(styled)
        .into_any_element()
}
pub type LineStart = Rc<dyn Fn(DiffSide, u32, &mut App)>;
pub type LineAction = Rc<dyn Fn(DiffSide, u32, &mut Window, &mut App)>;
pub type ExpandFold = Rc<dyn Fn(u32, &mut Window, &mut App)>;

pub struct LineActions {
    pub start: LineStart,
    pub finish: LineAction,
    pub comment: LineAction,
}
pub struct LineCell<'a> {
    pub side: DiffSide,
    pub number: u32,
    pub line: &'a kg_domain::DiffLine,
    pub changed: Option<&'a Range<usize>>,
    pub marked: bool,
    pub wrap: bool,
}
#[must_use]
pub fn line_cell(cell: &LineCell<'_>, actions: &LineActions, cx: &mut App) -> AnyElement {
    let &LineCell {
        side,
        number,
        line,
        changed,
        marked,
        wrap,
    } = cell;
    let color = match line.kind {
        DiffLineKind::Add => Some(theme::added(cx)),
        DiffLineKind::Remove => Some(cx.theme().danger),
        DiffLineKind::Context => None,
    };
    let background = color.map(|color| color.opacity(alpha::TINT));
    let width = line_width(&line.text, cx);
    let commentable = owns_comment(line, side, number);
    let mut row = h_flex()
        .when(!wrap, |row| row.min_w(width))
        .when(wrap, |row| row.w_full().min_w_0())
        .font_family(cx.theme().mono_font_family.clone())
        .group("review-line")
        .when(!wrap, |row| row.h(row_height()))
        .text_size(px(theme::type_mono(cx)))
        .line_height(row_height())
        .id(ElementId::Name(
            format!("review-line-{side:?}-{number}").into(),
        ))
        .when(commentable, |row| {
            let start = actions.start.clone();
            let finish = actions.finish.clone();
            row.on_mouse_down(MouseButton::Left, move |_, _, cx| {
                start(side, number, cx);
            })
            .on_mouse_up(MouseButton::Left, move |_, window, cx| {
                finish(side, number, window, cx);
            })
        })
        .when(!wrap, gpui::Styled::whitespace_nowrap)
        .items_start()
        .flex_shrink_0()
        .when_some(background, gpui::Styled::bg);
    row = row.child(gutter_cell(
        side,
        number,
        color,
        commentable,
        marked,
        &actions.comment,
        cx,
    ));
    let styled = styled_line(&line.text, changed, color);
    row.child(painted_line(styled, wrap, cx)).into_any_element()
}
fn gutter_cell(
    side: DiffSide,
    number: u32,
    color: Option<gpui::Hsla>,
    commentable: bool,
    marked: bool,
    on_comment: &LineAction,
    cx: &mut App,
) -> AnyElement {
    let mut gutter = h_flex()
        .id(ElementId::Name(format!("comment-{side:?}-{number}").into()))
        .relative()
        .w(gutter())
        .h(row_height())
        .flex_shrink_0()
        .items_center()
        .pr(px(space(SpaceStep::Sm, cx)))
        .text_color(color.unwrap_or(cx.theme().muted_foreground))
        .when(marked, |gutter| {
            gutter.child(
                div()
                    .absolute()
                    .right_0()
                    .top_0()
                    .bottom_0()
                    .w(px(FOCUS_WIDTH))
                    .bg(cx.theme().ring),
            )
        })
        .when_some(color, |gutter, color| {
            gutter
                .bg(color.opacity(alpha::GUTTER_TINT))
                .border_l(px(FOCUS_WIDTH))
                .border_color(color)
        });
    if commentable {
        gutter = gutter.child(
            h_flex()
                .size(px(fixed::MARK_SLOT))
                .flex_none()
                .justify_center()
                .rounded(cx.theme().radius / 2.)
                .bg(cx.theme().primary)
                .invisible()
                .group_hover("review-line", gpui::Styled::visible)
                .child(
                    Icon::new(kg_kit::icons::IconName::Plus)
                        .xsmall()
                        .text_color(cx.theme().primary_foreground),
                ),
        );
    }
    let gutter = gutter.child(div().flex_1().text_right().child(number.to_string()));
    if commentable {
        let on_comment = on_comment.clone();
        gutter
            .ui_observe_as(Facts::button("Add comment"))
            .on_click(move |_, window, cx| on_comment(side, number, window, cx))
            .into_any_element()
    } else {
        gutter
            .ui_observe_as(Facts::label("Line number", number.to_string()))
            .into_any_element()
    }
}
const MIN_COLUMNS: usize = 40;
#[must_use]
pub fn side_by_side_room(cx: &App) -> f32 {
    2. * (theme::mono_width(MIN_COLUMNS, cx) + f32::from(gutter()) + review::SPLIT_INSET)
}
#[must_use]
pub fn fold_closed(
    key: u32,
    lines: &[kg_domain::DiffLine],
    compact: bool,
    on_expand: ExpandFold,
    cx: &App,
) -> AnyElement {
    h_flex()
        .id(ElementId::Name(format!("review-fold-{key}").into()))
        .ui_observe_as(Facts::button(format!("{} unmodified lines", lines.len())))
        .w_full()
        .when(compact, |row| row.h(row_height()))
        .when(!compact, |row| row.h(px(space(SpaceStep::Xl, cx))))
        .items_center()
        .bg(cx.theme().secondary.opacity(alpha::FOLD))
        .hover(|row| row.bg(cx.theme().secondary))
        .type_caption(cx)
        .text_color(cx.theme().muted_foreground)
        .child(
            h_flex().w(gutter()).flex_none().justify_center().child(
                Icon::new(kg_kit::icons::IconName::ChevronsUpDown)
                    .xsmall()
                    .text_color(cx.theme().muted_foreground),
            ),
        )
        .child(
            div()
                .pl(px(space(SpaceStep::Xs, cx)))
                .child(format!("{} unmodified lines", lines.len())),
        )
        .on_click(move |_, window, cx| on_expand(key, window, cx))
        .into_any_element()
}
