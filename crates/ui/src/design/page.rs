//! The two pieces every page and every empty column share: one header row, and one way to say why
//! a column is empty and what to do about it.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{
    ActiveTheme as _, IconName, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Action, AnyElement, App, ElementId, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, RenderOnce, SharedString, StatefulInteractiveElement as _, Styled as _,
    Window, div, px,
};

use crate::brand;
use crate::theme::{SpaceScale as _, SpaceStep, TypeScale as _, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

// The tooltip the one close control everywhere carries, with the key that also closes the page.
const CLOSE_TIP: &str = "Close  Esc";

#[derive(IntoElement)]
pub(crate) struct PageHeader {
    id: &'static str,
    title: &'static str,
    subtitle: Option<SharedString>,
    actions: Option<AnyElement>,
    close: Option<PageClose>,
}

// The page's close: its reported id, its Tab stop, and what a click does. A page whose Escape key
// is an action passes that action; a page that closes itself passes a run.
pub(crate) struct PageClose {
    id: &'static str,
    focus: FocusHandle,
    handler: Handler,
}

type Run = Box<dyn Fn(&mut Window, &mut App)>;

enum Handler {
    Action(Box<dyn Action>),
    Run(Run),
}

impl Handler {
    fn run(&self, window: &mut Window, cx: &mut App) {
        match self {
            Self::Action(action) => window.dispatch_action(action.boxed_clone(), cx),
            Self::Run(run) => run(window, cx),
        }
    }
}

impl PageClose {
    pub(crate) fn action(
        id: &'static str,
        focus: FocusHandle,
        action: impl Action + 'static,
    ) -> Self {
        Self {
            id,
            focus,
            handler: Handler::Action(Box::new(action)),
        }
    }

    pub(crate) fn run(
        id: &'static str,
        focus: FocusHandle,
        run: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id,
            focus,
            handler: Handler::Run(Box::new(run)),
        }
    }

    fn element(self) -> AnyElement {
        let Self { id, focus, handler } = self;
        let handler = std::rc::Rc::new(handler);
        let clicked = handler.clone();
        let control = focus.clone();
        let keyed = focus.clone();
        let keys = handler;
        div()
            .id(id)
            .occlude()
            .ui_report_as(Facts {
                focus: Some(focus.clone()),
                ..Facts::button("Close")
            })
            .child(
                Button::new(ElementId::Name(format!("{id}-button").into()))
                    .small()
                    .ghost()
                    .icon(IconName::Close)
                    .accessibility_label("Close")
                    .tooltip(CLOSE_TIP)
                    .track_focus(&focus)
                    .tab_stop(true)
                    // The kit's own Enter path needs the element's exact focus at prepaint, which
                    // a page's own Tab walk moves past; the keys are taken here once, for both.
                    .on_key_down(move |event, window, cx| {
                        let stroke = &event.keystroke;
                        if stroke.modifiers.modified()
                            || (stroke.key != "enter" && stroke.key != "space")
                        {
                            return;
                        }
                        window.prevent_default();
                        cx.stop_propagation();
                        window.focus(&keyed, cx);
                        keys.run(window, cx);
                    })
                    .on_click(move |_, window, cx| {
                        window.focus(&control, cx);
                        clicked.run(window, cx);
                    }),
            )
            .into_any_element()
    }
}

impl PageHeader {
    pub(crate) fn new(id: &'static str, title: &'static str) -> Self {
        Self {
            id,
            title,
            subtitle: None,
            actions: None,
            close: None,
        }
    }

    pub(crate) fn subtitle(mut self, subtitle: impl Into<SharedString>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    // The page's own controls, drawn to the left of Close.
    pub(crate) fn actions(mut self, actions: impl IntoElement) -> Self {
        self.actions = Some(actions.into_any_element());
        self
    }

    pub(crate) fn close(mut self, close: PageClose) -> Self {
        self.close = Some(close);
        self
    }
}

impl RenderOnce for PageHeader {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let PageHeader {
            id,
            title,
            subtitle,
            actions,
            close,
        } = self;
        let close = close.map(PageClose::element);
        let text = v_flex()
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .id(id)
                    .ui_container()
                    .aria_label(title)
                    .type_title(cx)
                    .font_semibold()
                    .child(title),
            )
            .when_some(subtitle, |column, subtitle| {
                column.child(div().type_small(cx).text_color(muted).child(subtitle))
            });
        h_flex()
            .id(ElementId::Name(format!("{id}-row").into()))
            .ui_container()
            .w_full()
            .items_center()
            .justify_between()
            .gap_sm(cx)
            .child(text)
            .child(
                h_flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap_sm(cx)
                    .children(actions)
                    .children(close),
            )
    }
}

#[derive(IntoElement)]
pub(crate) struct Empty {
    id: &'static str,
    title: &'static str,
    line: &'static str,
    mark: Option<AnyElement>,
    action: Option<AnyElement>,
}

impl Empty {
    pub(crate) fn new(id: &'static str, title: &'static str, line: &'static str) -> Self {
        Self {
            id,
            title,
            line,
            mark: None,
            action: None,
        }
    }

    // The one mark the decision gives an empty column; a page may draw its own instead.
    pub(crate) fn mark(mut self, mark: impl IntoElement) -> Self {
        self.mark = Some(mark.into_any_element());
        self
    }

    pub(crate) fn action(mut self, action: impl IntoElement) -> Self {
        self.action = Some(action.into_any_element());
        self
    }
}

impl RenderOnce for Empty {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let mark = self
            .mark
            .unwrap_or_else(|| brand::mark(muted.opacity(0.3), 40.).into_any_element());
        v_flex()
            .id(self.id)
            .ui_observe_as(Facts::label(self.title, self.line))
            .items_center()
            .justify_center()
            .gap_sm(cx)
            .py(px(space(SpaceStep::Xl, cx)))
            .child(mark)
            .child(
                div()
                    .type_body(cx)
                    .font_semibold()
                    .text_center()
                    .child(self.title),
            )
            .child(
                div()
                    .id(ElementId::Name(format!("{}-line", self.id).into()))
                    .ui_container()
                    .aria_label(self.line)
                    .type_small(cx)
                    .text_color(muted)
                    .text_center()
                    .max_w(px(360.))
                    .child(self.line),
            )
            .children(self.action)
    }
}
