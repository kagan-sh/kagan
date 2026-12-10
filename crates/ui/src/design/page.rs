//! The two pieces every page and every empty column share: one header row, and one way to say why
//! a column is empty and what to do about it.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Action, AnyElement, App, ElementId, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, RenderOnce, SharedString, StatefulInteractiveElement as _, Styled as _,
    Window, div, px,
};

use crate::theme::{SpaceScale as _, SpaceStep, TypeScale as _, fixed, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

// The tooltip the one close control everywhere carries, with the key that also closes the page.
const CLOSE_TIP: &str = "Close  Esc";

#[derive(IntoElement)]
pub(crate) struct PageHeader {
    id: &'static str,
    title: &'static str,
    crumb: Option<AnyElement>,
    title_element: Option<AnyElement>,
    subtitle: Option<SharedString>,
    actions: Option<AnyElement>,
    close: Option<PageClose>,
}

// The page's close: its reported id, its Tab stop, and what a click does. A page whose Escape key
// is an action passes that action; a page that closes itself passes a run.
pub(crate) struct PageClose {
    id: &'static str,
    focus: FocusHandle,
    context: Option<&'static str>,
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
            context: None,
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
            context: None,
            handler: Handler::Run(Box::new(run)),
        }
    }

    // The Close's own key context, so a page can bind Escape there when the page's Escape path
    // belongs to an input the empty state hides.
    pub(crate) fn context(mut self, context: &'static str) -> Self {
        self.context = Some(context);
        self
    }

    fn element(self) -> AnyElement {
        let Self {
            id,
            focus,
            context,
            handler,
        } = self;
        let handler = std::rc::Rc::new(handler);
        let clicked = handler.clone();
        let control = focus.clone();
        let keyed = focus.clone();
        let keys = handler;
        div()
            .id(id)
            .when_some(context, gpui_kit::InteractiveElement::key_context)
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
                    // The kit's key-up activation needs the element's exact focus at prepaint,
                    // which a page's own Tab walk moves past, so Enter and Space are taken here.
                    // Its key-down listener has already recorded the press: what stops a second
                    // click is the close redrawing its page away before key-up removes this
                    // element, so a close action that does not notify would fire twice.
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
            crumb: None,
            title_element: None,
            subtitle: None,
            actions: None,
            close: None,
        }
    }

    /// A quiet line above the title, such as `Automations / project`.
    pub(crate) fn crumb(mut self, crumb: impl IntoElement) -> Self {
        self.crumb = Some(crumb.into_any_element());
        self
    }

    /// The title drawn as something a person edits, in place of the title's words.
    pub(crate) fn title_element(mut self, title: impl IntoElement) -> Self {
        self.title_element = Some(title.into_any_element());
        self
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
            crumb,
            title_element,
            subtitle,
            actions,
            close,
        } = self;
        let close = close.map(PageClose::element);
        let title = title_element.unwrap_or_else(|| {
            div()
                .id(id)
                .ui_container()
                .aria_label(title)
                .type_title(cx)
                .font_semibold()
                .child(title)
                .into_any_element()
        });
        v_flex()
            .id(ElementId::Name(format!("{id}-row").into()))
            .ui_container()
            .w_full()
            .children(crumb)
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_sm(cx)
                    .child(div().flex_1().min_w_0().child(title))
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_sm(cx)
                            .children(actions)
                            .children(close),
                    ),
            )
            .when_some(subtitle, |column, subtitle| {
                column.child(
                    div()
                        .id(ElementId::Name(format!("{id}-subtitle").into()))
                        .ui_container()
                        .min_w_0()
                        .text_ellipsis()
                        .type_caption(cx)
                        .text_color(muted)
                        .child(subtitle),
                )
            })
    }
}

#[derive(IntoElement)]
pub(crate) struct Empty {
    id: &'static str,
    title: &'static str,
    line: &'static str,
    mark: IconName,
    action: Option<AnyElement>,
    page: bool,
}

impl Empty {
    pub(crate) fn new(
        id: &'static str,
        title: &'static str,
        line: &'static str,
        mark: IconName,
    ) -> Self {
        Self {
            id,
            title,
            line,
            mark,
            action: None,
            page: false,
        }
    }

    /// The empty state fills a page of its own, so its title is the serif display moment. A caller
    /// inside a column leaves it off and keeps the body semibold.
    pub(crate) fn page(mut self) -> Self {
        self.page = true;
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
        v_flex()
            .id(self.id)
            .ui_observe_as(Facts::label(self.title, self.line))
            .items_center()
            .justify_center()
            .gap_sm(cx)
            .py(px(space(SpaceStep::Xl, cx)))
            .child(
                Icon::new(self.mark)
                    .size(px(fixed::EMPTY_MARK))
                    .text_color(muted),
            )
            .child(if self.page {
                crate::design::display_serif(cx)
                    .text_center()
                    .child(self.title)
                    .into_any_element()
            } else {
                div()
                    .type_body(cx)
                    .font_semibold()
                    .text_center()
                    .child(self.title)
                    .into_any_element()
            })
            .child(
                div()
                    .id(ElementId::Name(format!("{}-line", self.id).into()))
                    .ui_container()
                    .aria_label(self.line)
                    .type_caption(cx)
                    .text_color(muted)
                    .text_center()
                    .max_w(px(fixed::EMPTY_LINE))
                    .child(self.line),
            )
            .children(self.action)
    }
}
