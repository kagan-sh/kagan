use gpui::{
    App, AppContext as _, Bounds, Context, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Role, SharedString, Styled as _, Subscription, Task,
    TitlebarOptions, Window, WindowBounds, WindowOptions, div, px, size,
};
use kg_kit::component::{ActiveTheme as _, v_flex};

use crate::theme::{SpaceStep, TypeScale as _, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

pub(crate) fn show(message: SharedString, cx: &mut App) -> Task<gpui::Result<()>> {
    let opening = crate::presentation::open_root_window(options(cx), cx, |_, cx| {
        cx.new(|cx| StartFailed {
            message,
            _quit: cx.on_release(|_, cx| cx.quit()),
        })
    });
    cx.spawn(async move |cx| {
        opening.await?;
        cx.update(crate::presentation::activate);
        Ok(())
    })
}

pub(crate) fn options(cx: &mut App) -> WindowOptions {
    crate::prepare_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(
                    px(crate::design::geometry::shell::FAILED_WIDTH),
                    px(crate::design::geometry::shell::FAILED_HEIGHT),
                ),
                cx,
            ))),
            titlebar: Some(TitlebarOptions {
                title: Some("kagan could not start".into()),
                ..TitlebarOptions::default()
            }),
            is_resizable: false,
            is_minimizable: false,
            ..WindowOptions::default()
        },
        cx,
    )
}

struct StartFailed {
    message: SharedString,
    _quit: Subscription,
}

impl Render for StartFailed {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        v_flex()
            .id("start-failed")
            .size_full()
            .gap(px(space(SpaceStep::Lg, cx)))
            .p(px(space(SpaceStep::Xl, cx)))
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(
                div()
                    .id("start-failed-message")
                    .type_caption(cx)
                    .child(self.message.clone())
                    .ui_observe_as(Facts {
                        role: Role::Label,
                        ..Facts::button(self.message.clone())
                    }),
            )
            .child(
                div().mt_auto().child(
                    crate::design::Button::primary("start-failed-quit", "Quit")
                        .on_click(|_, _, cx| cx.quit()),
                ),
            )
            .ui_container()
    }
}
