use gpui::{App, Global, Window, WindowOptions};
use gpui::{AppContext as _, Task};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Presentation {
    /// A window the person sees. Showing it brings the app forward.
    #[default]
    Window,
    /// A window that is never shown or activated. `kg ui screenshot` still captures it.
    Offscreen,
}

struct Current(Presentation);

impl Global for Current {}

/// Sets how every window this app opens is presented. Call before the first window opens.
pub fn set_presentation(cx: &mut App, presentation: Presentation) {
    cx.set_global(Current(presentation));
}

pub(crate) fn is_offscreen(cx: &App) -> bool {
    cx.try_global::<Current>()
        .is_some_and(|current| current.0 == Presentation::Offscreen)
}

/// Keeps a new window off the screen and out of focus when the windows are offscreen.
pub(crate) fn apply(options: &mut WindowOptions, cx: &App) {
    if is_offscreen(cx) {
        options.show = false;
        options.focus = false;
    }
}

pub(crate) fn activate(cx: &mut App) {
    if !is_offscreen(cx) {
        cx.activate(true);
    }
}

pub(crate) fn activate_window(window: &Window, cx: &App) {
    if !is_offscreen(cx) {
        window.activate_window();
    }
}

pub(crate) fn open_root_window<V: gpui::Render>(
    options: gpui::WindowOptions,
    cx: &mut App,
    build: impl FnOnce(&mut gpui::Window, &mut App) -> gpui::Entity<V> + 'static,
) -> Task<gpui::Result<(gpui::AnyWindowHandle, gpui::Entity<V>)>> {
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let window = cx.open_window(options, {
        let slot = slot.clone();
        move |window, cx| {
            let view = build(window, cx);
            *slot.borrow_mut() = Some(view.clone());
            cx.new(|cx| kg_kit::base::Root::new(view, window, cx))
        }
    });
    cx.spawn(async move |_| {
        let window = window.await?;
        let view = slot
            .borrow_mut()
            .take()
            .ok_or_else(|| std::io::Error::other("open_root_window built no view"))?;
        Ok((window.into(), view))
    })
}
