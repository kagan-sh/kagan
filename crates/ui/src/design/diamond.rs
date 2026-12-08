//! The one shape C37 draws: a diamond. Filled is yours, hollow is the agent's.

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    AnyElement, App, Bounds, IntoElement, PathBuilder, Pixels, Styled as _, canvas, point, px,
};

/// A diamond's fill: yours, or the agent's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Diamond {
    Yours,
    Agent,
}

impl Diamond {
    /// A `size`-point diamond, in the ink of its speaker.
    pub(crate) fn mark(self, size: f32, cx: &App) -> AnyElement {
        let (filled, color) = match self {
            Self::Yours => (true, cx.theme().foreground),
            Self::Agent => (false, cx.theme().muted_foreground),
        };
        canvas(
            |_, _, _| {},
            move |bounds: Bounds<Pixels>, (), window: &mut gpui_kit::Window, _: &mut App| {
                let centre = bounds.center();
                let points = [
                    point(centre.x, bounds.origin.y),
                    point(bounds.right(), centre.y),
                    point(centre.x, bounds.bottom()),
                    point(bounds.origin.x, centre.y),
                ];
                let mut path = if filled {
                    PathBuilder::fill()
                } else {
                    PathBuilder::stroke(px(1.))
                };
                path.move_to(points[0]);
                for point in &points[1..] {
                    path.line_to(*point);
                }
                path.close();
                if let Ok(path) = path.build() {
                    window.paint_path(path, color);
                }
            },
        )
        .size(px(size))
        .into_any_element()
    }
}
