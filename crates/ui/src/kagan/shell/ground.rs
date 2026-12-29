use crate::{design::radius, ui_observe::UiObserveExt as _};
use gpui::{
    AnyElement, App, Hsla, InteractiveElement as _, IntoElement as _, ParentElement as _,
    Styled as _, div, px,
};
use kg_kit::component::ActiveTheme as _;

pub(in crate::kagan) fn corner_masks(id: &'static str, cx: &App) -> AnyElement {
    let r = radius(cx);
    let step = crate::design::fixed::CORNER_STEP;
    let mut masks = Vec::new();
    for (top, left) in [(true, true), (true, false), (false, true), (false, false)] {
        let mut row = 0u16;
        while f32::from(row) * step < r {
            let y = f32::from(row) * step;
            let width = r - (r * r - (r - y - step / 2.).powi(2)).max(0.).sqrt();
            row += 1;
            if width < 0.2 {
                continue;
            }
            let strip = div()
                .absolute()
                .h(px(step))
                .w(px(width + 0.7))
                .bg(crate::theme::sky(cx));
            let strip = match (top, left) {
                (true, true) => strip.top(px(y)).left_0(),
                (true, false) => strip.top(px(y)).right_0(),
                (false, true) => strip.bottom(px(y)).left_0(),
                (false, false) => strip.bottom(px(y)).right_0(),
            };
            masks.push(strip);
        }
    }
    div()
        .id(id)
        .ui_container()
        .absolute()
        .inset_0()
        .children(masks)
        .into_any_element()
}

pub(in crate::kagan) fn page_ground(cx: &App) -> Hsla {
    cx.theme().background
}
