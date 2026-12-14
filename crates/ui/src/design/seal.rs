use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _};
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, App, BoxShadow, ElementId, Hsla,
    InteractiveElement as _, IntoElement, ParentElement as _, StatefulInteractiveElement as _,
    Styled as _, Transformation, div, percentage, px,
};

use crate::brand::{SEAL_ENDED, SEAL_FAILED, SEAL_WORKING};
use crate::theme::Tone;
use crate::ui_observe::UiObserveExt as _;

const SEAL: f32 = 16.;
const GLYPH: f32 = 10.;
pub(crate) const SEAL_TURN: Duration = Duration::from_secs(3);

/// What a thread runs, as its seal draws it.
#[derive(Clone)]
pub(crate) enum Glyph {
    Agent(&'static str),
    Terminal,
    Chat,
    Custom(std::sync::Arc<[u8]>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Idle,
    Working,
    Needs,
    Failed,
    Ended,
}

impl State {
    fn of(tone: Tone) -> Self {
        match tone {
            Tone::Busy => Self::Working,
            Tone::Needs => Self::Needs,
            Tone::Failed => Self::Failed,
            Tone::Ended => Self::Ended,
            Tone::Waiting | Tone::Done | Tone::Idle => Self::Idle,
        }
    }
}

/// A thread's leading mark: what runs it, and the shape of its state.
pub(crate) struct Seal {
    id: String,
    tone: Tone,
    glyph: Glyph,
    name: String,
}

impl Seal {
    pub(crate) fn new(
        id: impl Into<String>,
        tone: Tone,
        glyph: Glyph,
        name: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            tone,
            glyph,
            name: name.into(),
        }
    }

    pub(crate) fn build(self, cx: &mut App) -> AnyElement {
        let state = State::of(self.tone);
        let word = self.tone.word();
        let tip = format!("{} · {word}", self.name);
        let mut seal = div()
            .id(ElementId::Name(format!("thread-mark-{}", self.id).into()))
            .size(px(SEAL))
            .flex_shrink_0()
            .relative()
            .rounded_full()
            .flex()
            .justify_center()
            .items_center()
            .aria_label(word)
            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            .child(glyph(self.glyph));
        match state {
            State::Idle => {}
            State::Needs => {
                let needs = self.tone.color(cx);
                seal = seal.border_1().border_color(needs).shadow(vec![
                    BoxShadow::new(px(0.), px(0.), needs.opacity(0.45)).blur_radius(px(4.)),
                ]);
            }
            State::Working => seal = seal.child(working_rim(self.tone.color(cx), cx)),
            State::Failed => seal = seal.child(rim(SEAL_FAILED, self.tone.color(cx))),
            State::Ended => seal = seal.child(rim(SEAL_ENDED, cx.theme().muted_foreground)),
        }
        seal.ui_container().into_any_element()
    }
}

fn glyph(glyph: Glyph) -> AnyElement {
    let icon = match glyph {
        Glyph::Agent(path) => Icon::empty().path(path),
        Glyph::Terminal => Icon::new(IconName::SquareTerminal),
        Glyph::Chat => Icon::new(IconName::MessagesSquare),
        Glyph::Custom(bytes) => Icon::default().data(bytes.as_ref()),
    };
    icon.with_size(px(GLYPH)).into_any_element()
}

// The rim sits over the glyph's slot; only the glyph takes the row's muted/ink step, so each rim
// names its own state.
fn rim(path: &'static str, color: Hsla) -> AnyElement {
    frame(
        Icon::empty()
            .path(path)
            .with_size(px(SEAL))
            .text_color(color)
            .into_any_element(),
    )
}

// The working rim turns like a moon phase. Under reduce motion it stays where it was drawn.
pub(crate) fn working_rim_sized(size: f32, color: Hsla, cx: &App) -> AnyElement {
    let icon = Icon::empty()
        .path(SEAL_WORKING)
        .with_size(px(size))
        .text_color(color);
    if cx.reduce_motion() {
        return icon.into_any_element();
    }
    let turn = Animation::new(SEAL_TURN).repeat_synced();
    icon.with_animation("seal-turn", turn, |icon, delta| {
        #[cfg(test)]
        crate::theme::drew_working_seal(delta);
        icon.transform(Transformation::rotate(percentage(delta)))
    })
    .into_any_element()
}

fn working_rim(color: Hsla, cx: &App) -> AnyElement {
    frame(working_rim_sized(SEAL, color, cx))
}

pub(crate) fn lunar_seal(size: f32, color: Hsla, cx: &App) -> AnyElement {
    let core = div().size(px(4.)).rounded_full().bg(color);
    let core = if cx.reduce_motion() {
        core.opacity(0.75).into_any_element()
    } else {
        let breathe = Animation::new(SEAL_TURN).repeat_synced();
        core.with_animation("seal-core", breathe, |core, delta| {
            core.opacity(super::motion::seal_core_alpha(delta))
        })
        .into_any_element()
    };
    div()
        .relative()
        .size(px(size))
        .flex_none()
        .rounded_full()
        .border_1()
        .border_color(color.opacity(0.22))
        .flex()
        .items_center()
        .justify_center()
        .child(frame(working_rim_sized(size, color, cx)))
        .child(core)
        .into_any_element()
}

fn frame(rim: AnyElement) -> AnyElement {
    div()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .child(rim)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{State, Tone};

    #[test]
    fn each_tone_names_the_state_its_rim_tells() {
        assert_eq!(State::of(Tone::Busy), State::Working);
        assert_eq!(State::of(Tone::Needs), State::Needs);
        assert_eq!(State::of(Tone::Failed), State::Failed);
        assert_eq!(State::of(Tone::Ended), State::Ended);
        for tone in [Tone::Waiting, Tone::Done, Tone::Idle] {
            assert_eq!(State::of(tone), State::Idle, "{tone:?} draws a rim");
        }
    }
}
