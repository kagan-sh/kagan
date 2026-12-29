pub use crate::design::geometry::composer::COLUMN;
use crate::design::note::ComposerNote;
use crate::design::{SpaceStep, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;
use gpui::{
    AnyElement, App, Entity, ExternalPaths, Focusable as _, InteractiveElement as _, IntoElement,
    KeyDownEvent, ParentElement as _, Role, Styled as _, Window, div, px,
};
use kg_kit::component::ActiveTheme as _;
use kg_kit::component::input::{Paste, Textarea, TextareaState};
use kg_kit::component::{Sizable as _, v_flex};
use std::rc::Rc;
pub struct Shown {
    pub turn: Turn,
    pub ready: bool,
    pub focused: bool,
    pub archived: bool,
}
#[derive(Clone, Copy)]
pub enum Turn {
    Waiting,
    Answering,
    Stopped,
}
impl Shown {
    #[must_use]
    pub fn chip(&self) -> bool {
        self.turn.running() && !self.archived
    }
}
impl Turn {
    #[must_use]
    pub fn of(answering: bool, running: bool) -> Self {
        if answering {
            Self::Answering
        } else if running {
            Self::Waiting
        } else {
            Self::Stopped
        }
    }
    #[must_use]
    pub fn running(self) -> bool {
        !matches!(self, Self::Stopped)
    }
}
pub type ShellAction = Rc<dyn Fn(&mut Window, &mut App)>;
pub type ShellKey = Rc<dyn Fn(&KeyDownEvent, &mut Window, &mut App)>;
pub type ShellDrop = Rc<dyn Fn(&ExternalPaths, &mut Window, &mut App)>;

pub struct ComposerShell<'a> {
    pub focused: bool,
    pub prompt: &'a Entity<TextareaState>,
    pub stopped: bool,
    pub hint: &'a str,
    pub handoff: Option<AnyElement>,
    pub refs: Option<AnyElement>,
    pub history: Option<AnyElement>,
    pub attachments: Option<AnyElement>,
    pub note: Option<ComposerNote>,
    pub toolbar: AnyElement,
    pub on_paste: ShellAction,
    pub on_key_down: ShellKey,
    pub on_drop: ShellDrop,
}
#[must_use]
pub fn composer_shell(shell: ComposerShell<'_>, cx: &App) -> AnyElement {
    let ComposerShell {
        focused,
        prompt,
        stopped,
        hint,
        handoff,
        refs,
        history,
        attachments,
        note,
        toolbar,
        on_paste,
        on_key_down,
        on_drop,
    } = shell;
    let border = if focused {
        cx.theme().ring
    } else {
        cx.theme().input
    };
    v_flex()
        .id("chat-box")
        .group("chat-box")
        .ui_container()
        .w_full()
        .p(px(space(SpaceStep::Md, cx)))
        .border_1()
        .border_color(border)
        .rounded(cx.theme().radius)
        .bg(cx.theme().secondary)
        .capture_action(move |_: &Paste, window: &mut Window, cx: &mut App| on_paste(window, cx))
        .capture_key_down(
            move |event: &KeyDownEvent, window: &mut Window, cx: &mut App| {
                on_key_down(event, window, cx);
            },
        )
        .on_drop(
            move |paths: &ExternalPaths, window: &mut Window, cx: &mut App| {
                on_drop(paths, window, cx);
            },
        )
        .children(handoff)
        .children(refs)
        .child(composer_area(prompt, stopped, hint, cx))
        .children(history)
        .children(attachments)
        .children(note.map(|note| {
            let facts = Facts::label(note.tone().word(), note.text());
            div()
                .id("chat-note")
                .ui_observe_as(facts)
                .child(crate::design::note::line("chat-note-line", &note, cx))
        }))
        .child(toolbar)
        .into_any_element()
}
fn composer_area(
    prompt: &Entity<TextareaState>,
    stopped: bool,
    hint: &str,
    cx: &App,
) -> impl IntoElement {
    let value = prompt.read(cx).value().to_string();
    div()
        .relative()
        .overflow_hidden()
        .pb(px(space(SpaceStep::Sm, cx)))
        .child(
            div()
                .id("chat-prompt")
                .ui_observe_as(Facts {
                    role: Role::TextInput,
                    name: "Prompt".into(),
                    value: Some(value.into()),
                    disabled: stopped,
                    selected: None,
                    focus: Some(prompt.read(cx).focus_handle(cx)),
                    hint: Some(hint.into()),
                })
                .child(
                    Textarea::new(prompt)
                        .bordered(false)
                        .appearance(false)
                        .readonly(stopped)
                        .text_size(px(crate::theme::type_body(cx)))
                        .small(),
                ),
        )
}
