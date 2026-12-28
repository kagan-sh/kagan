use std::cell::{Cell, RefCell};

use gpui::{App, AppContext as _, Global, IntoElement as _};
use kg_kit::component::ActiveTheme as _;

use super::controls::confirm_footer;
use super::show;
use crate::HostClient;

struct QuitPrompt;
impl Global for QuitPrompt {}
struct Quitting;
impl Global for Quitting {}
struct Confirmed;
impl Global for Confirmed {}

thread_local! {
    static APP: RefCell<Option<gpui::AsyncApp>> = const { RefCell::new(None) };
    static REQUESTS: Cell<usize> = const { Cell::new(0) };
}

pub(crate) fn prepare(cx: &mut App) {
    let app = cx.to_async();
    APP.with(|slot| *slot.borrow_mut() = Some(app));
    #[cfg(target_os = "macos")]
    install_should_terminate();
    // The hook lives as long as the app, so it is detached rather than kept in a global.
    cx.on_window_closed(|cx, _| quit_if_none_left(cx)).detach();
}

// macOS keeps the app in the Dock when its last window closes. Elsewhere that close ends kagan
// as Quit does, without the prompt: no window is left to ask in.
fn quit_if_none_left(cx: &mut App) {
    if cfg!(target_os = "macos") {
        return;
    }
    // Only kagan's own windows count.
    if super::kagan_windows(cx).is_empty()
        && !cx.has_global::<Quitting>()
        && !cx.has_global::<Confirmed>()
    {
        stop_then(cx, finish_if_none_left);
    }
}

pub(crate) fn ask(cx: &mut App) {
    // The menu action runs inside the window update, so the dialog waits until that returns.
    cx.defer(present);
}

fn present(cx: &mut App) {
    if cx.has_global::<Quitting>() {
        return;
    }
    if cx.has_global::<QuitPrompt>() {
        let open = super::front(cx).is_some_and(|(handle, _)| {
            cx.update_window(handle, |_, window, cx| {
                crate::design::modal::is_open(window, cx)
            })
            .unwrap_or(false)
        });
        if open {
            return;
        }
        decline(cx);
    }
    let count = running(cx);
    if count == 0 {
        finish(cx);
        return;
    }
    let shown = show(cx);
    cx.spawn(async move |cx| {
        if shown.await.is_err() {
            return;
        }
        cx.update(|cx| {
            if cx.has_global::<Quitting>() || cx.has_global::<QuitPrompt>() {
                return;
            }
            let live = running(cx);
            if live == 0 {
                finish(cx);
                return;
            }
            let Some((handle, _)) = super::front(cx) else {
                return;
            };
            open_quit_prompt(handle, live, cx);
        });
    })
    .detach();
}

fn open_quit_prompt(handle: gpui::AnyWindowHandle, running: usize, cx: &mut App) {
    let description = consequence(running);
    cx.set_global(QuitPrompt);
    let focus = cx.focus_handle();
    let opened = cx.update_window(handle, move |_, window, cx| {
        let footer_focus = focus.clone();
        let text = description.clone();
        crate::design::modal::Modal::new()
            .title("Quit kagan?")
            .description_text(description)
            .footer(move |_, cx| {
                confirm_footer(
                    "quit",
                    "Quit",
                    &footer_focus,
                    cx.theme().danger,
                    cx.theme().danger_foreground,
                    cx,
                )
                .into_any_element()
            })
            .on_ok(|_, cx| {
                accept(cx);
                true
            })
            .on_cancel(|_, cx| {
                decline(cx);
                true
            })
            .open(window, cx);
        let _ = text;
        window.focus(&focus, cx);
    });
    if opened.is_err() {
        decline(cx);
    }
}

pub(crate) fn finish(cx: &mut App) {
    cx.set_global(Confirmed);
    #[cfg(test)]
    REQUESTS.with(|requests| requests.set(requests.get() + 1));
    cx.shutdown();
    cx.quit();
}

#[cfg(test)]
pub(crate) fn quit_requests() -> usize {
    REQUESTS.with(Cell::get)
}

pub(super) fn accept(cx: &mut App) {
    stop_then(cx, finish);
}

fn finish_if_none_left(cx: &mut App) {
    if super::kagan_windows(cx).is_empty() {
        finish(cx);
    } else {
        HostClient::global(cx).quit_abandoned();
    }
}

fn stop_then(cx: &mut App, done: fn(&mut App)) {
    cx.set_global(Quitting);
    let stop = HostClient::global(cx).stop_for_quit(cx);
    cx.spawn(async move |cx| {
        let result = stop.await;
        cx.update(|cx| {
            decline(cx);
            cx.remove_global::<Quitting>();
            if let Err(error) = result {
                kg_core::log::error(format_args!(
                    "could not stop programs before quitting: {error}"
                ));
            }
            done(cx);
        });
    })
    .detach();
}

fn decline(cx: &mut App) {
    if cx.has_global::<QuitPrompt>() {
        cx.remove_global::<QuitPrompt>();
    }
}

fn running(cx: &App) -> usize {
    HostClient::global(cx).running_programs(cx)
}

pub(super) fn consequence(running: usize) -> String {
    if running == 1 {
        "1 running program will stop; its thread starts again when it is shown or sent text."
            .to_string()
    } else {
        format!(
            "{running} running programs will stop; their threads start again when they are shown or sent text."
        )
    }
}

#[cfg(target_os = "macos")]
fn install_should_terminate() {
    use std::sync::atomic::{AtomicBool, Ordering};

    use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};

    static INSTALLED: AtomicBool = AtomicBool::new(false);
    if INSTALLED.load(Ordering::SeqCst) {
        return;
    }
    let Some(class) = AnyClass::get(c"GPUIApplicationDelegate") else {
        return;
    };
    // SAFETY: the class is GPUI's app delegate, the selector is AppKit's
    // terminate hook, and the function's ABI matches `Q@:@`.
    let added = unsafe {
        objc2::ffi::class_addMethod(
            std::ptr::from_ref(class).cast_mut(),
            objc2::sel!(applicationShouldTerminate:),
            std::mem::transmute::<
                unsafe extern "C" fn(*mut AnyObject, Sel, *mut AnyObject) -> usize,
                Imp,
            >(application_should_terminate),
            c"Q@:@".as_ptr(),
        )
    };
    if added.as_bool() {
        INSTALLED.store(true, Ordering::SeqCst);
    }
}

#[cfg(target_os = "macos")]
fn dock_reply() -> usize {
    let app = APP.with(|slot| slot.borrow().clone());
    let Some(app) = app else {
        return 1;
    };
    if app.update(|cx| cx.has_global::<Confirmed>()) {
        return 1;
    }
    if app.update(|cx| cx.has_global::<Quitting>()) {
        return 0;
    }
    if app.update(|cx| running(cx)) == 0 {
        app.update(|cx| cx.set_global(Confirmed));
        return 1;
    }
    app.update(ask);
    0
}

// `AppKit` calls this on the main thread with the delegate and the application.
#[cfg(target_os = "macos")]
unsafe extern "C" fn application_should_terminate(
    _this: *mut objc2::runtime::AnyObject,
    _cmd: objc2::runtime::Sel,
    _sender: *mut objc2::runtime::AnyObject,
) -> usize {
    std::panic::catch_unwind(dock_reply).unwrap_or(1)
}

#[cfg(test)]
mod tests {
    use super::Confirmed;
    use gpui::TestAppContext;

    #[gpui::test]
    fn a_confirmed_quit_lives_in_the_app(cx: &mut TestAppContext) {
        cx.update(|cx| {
            super::finish(cx);
            assert!(cx.has_global::<Confirmed>());
        });
    }
}
