use gpui::{
    Action, AnyElement, App, Entity, FocusHandle, IntoElement, ParentElement as _, Styled as _,
    Window, div, px,
};
use kg_kit::base::actions::{SelectDown, SelectUp};
use kg_kit::component::IndexPath;
use kg_kit::component::command::CommandState;
use kg_kit::component::input::InputState;

use crate::design;
use crate::design::geometry::pages;
use crate::kagan::commands::state::Mode;

// The kit's `SelectUp` and `SelectDown` wrap around the list, so a page of steps would turn
// PageUp on a fresh list into a jump to its last row. Page one row at a time and give back the
// step that wraps, so both keys stop at the ends. Up from no row lands on the first row.
pub(super) fn page(
    rows: &Entity<CommandState>,
    field: &FocusHandle,
    count: usize,
    down: bool,
    window: &mut Window,
    cx: &mut App,
) {
    if !down && rows.read(cx).selected_index().is_none() {
        field.dispatch_action(&SelectDown, window, cx);
        return;
    }
    let (step, back): (&dyn Action, &dyn Action) = if down {
        (&SelectDown, &SelectUp)
    } else {
        (&SelectUp, &SelectDown)
    };
    // A step counts the rows it crosses, not the row it lands on: the kit skips a greyed row, so
    // a dispatch can pass one and a page of steps would pass the first row the card never showed.
    let mut crossed = 0;
    for _ in 0..count {
        let before = rows.read(cx).selected_index();
        field.dispatch_action(step, window, cx);
        let after = rows.read(cx).selected_index();
        if after == before {
            return;
        }
        let Some(after) = after else {
            return;
        };
        match before {
            // The step that picks up the first row is one row of the page.
            None => crossed += 1,
            Some(before) => {
                if wrapped(after, before, down) {
                    field.dispatch_action(back, window, cx);
                    return;
                }
                crossed += if after.section == before.section {
                    after.row.abs_diff(before.row)
                } else {
                    1
                };
            }
        }
        if crossed >= count {
            return;
        }
    }
}

fn wrapped(after: IndexPath, before: IndexPath, down: bool) -> bool {
    let key = |path: IndexPath| (path.section, path.row);
    if down {
        key(after) < key(before)
    } else {
        key(after) > key(before)
    }
}

// A page is the rows the card shows: its list caps at `COMMAND_HEIGHT` and keeps an 8-point
// inset, so the page keys move the highlight by one viewport instead of a fixed count that can
// overrun it.
pub(super) fn page_rows(heights: impl IntoIterator<Item = f32>) -> usize {
    let mut used = 0.;
    let mut rows = 0;
    for height in heights {
        if used + height > pages::COMMAND_HEIGHT - 8. {
            break;
        }
        used += height;
        rows += 1;
    }
    rows.max(1)
}

pub(super) fn search_row(
    mode: Mode,
    query: &Entity<InputState>,
    window: &Window,
    cx: &App,
) -> AnyElement {
    div()
        .px(px(crate::theme::space(crate::theme::SpaceStep::Sm, cx)))
        .pt(px(crate::theme::space(crate::theme::SpaceStep::Sm, cx)))
        .child(design::search_field(
            "command-search",
            mode.search_name(),
            query,
            window,
            cx,
        ))
        .into_any_element()
}
