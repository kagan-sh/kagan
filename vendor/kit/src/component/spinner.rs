use crate::component::{Icon, IconName, Sizable, Size};
use gpui::{
    Animation, AnimationExt as _, App, Hsla, IntoElement, ParentElement, RenderOnce, Styled as _,
    Transformation, Window, div, ease_in_out, percentage,
};
use std::time::Duration;

#[derive(IntoElement)]
pub struct Spinner {
    size: Size,
    color: Option<Hsla>,
}

impl Spinner {
    pub fn new() -> Self {
        Self {
            size: Size::Medium,
            color: None,
        }
    }

    pub fn color(mut self, color: Hsla) -> Self {
        self.color = Some(color);
        self
    }
}

impl Sizable for Spinner {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = size.into();
        self
    }
}

impl RenderOnce for Spinner {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let icon = Icon::new(IconName::Loader).with_size(self.size);
        let icon = match self.color {
            Some(color) => icon.text_color(color),
            None => icon,
        };
        if cx.reduce_motion() {
            return div().child(icon).into_element();
        }
        let animation = Animation::new(Duration::from_secs_f64(0.8))
            .repeat_synced()
            .with_easing(ease_in_out)
            .with_steps(16);
        let icon = icon.with_animation("circle", animation, |this, delta| {
            this.transform(Transformation::rotate(percentage(delta.clamp(0., 1.))))
        });
        div().child(icon).into_element()
    }
}
