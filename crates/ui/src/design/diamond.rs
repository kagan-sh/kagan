//! The one shape C37 draws: a diamond, filled for a run that ended fine, hatched for one that
//! failed, hollow for the run that has not happened yet.

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{AnyElement, App, IntoElement, ParentElement as _, Styled as _, div, px, svg};

/// What one diamond says about a run, as a shape so it reads without the colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Diamond {
    /// A run that started and has not failed.
    Ran,
    /// A run whose thread ended in an error.
    Failed,
    /// The run that has not happened yet.
    Next,
}

impl Diamond {
    /// The one filled diamond in a tone the caller owns: a meter's end cap, whose line is the
    /// ink and turns `needs` past a threshold.
    pub(crate) fn filled(size: f32, color: gpui_kit::Hsla) -> AnyElement {
        div()
            .flex_shrink_0()
            .size(px(size))
            .child(svg().path("marks/run.svg").size(px(size)).text_color(color))
            .into_any_element()
    }

    /// A `size`-point diamond in the ink of its state.
    pub(crate) fn mark(self, size: f32, cx: &App) -> AnyElement {
        let (path, color) = match self {
            Self::Ran => ("marks/run.svg", cx.theme().muted_foreground),
            // The hatch is what tells a failed run apart, so it stays when the colour is gone.
            Self::Failed => ("marks/run-failed.svg", cx.theme().danger),
            Self::Next => ("marks/next.svg", cx.theme().muted_foreground),
        };
        div()
            .flex_shrink_0()
            .size(px(size))
            .child(svg().path(path).size(px(size)).text_color(color))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_diamond_is_bundled() {
        use gpui_kit::AssetSource as _;
        for name in ["marks/run.svg", "marks/run-failed.svg", "marks/next.svg"] {
            assert!(
                crate::brand::Assets.load(name).unwrap().is_some(),
                "the diamond {name} is not bundled"
            );
        }
    }
}
