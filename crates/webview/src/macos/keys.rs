use objc2::{
    DeclaredClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained,
    runtime::AnyObject,
};
use objc2_app_kit::{NSAutoresizingMaskOptions, NSEvent, NSEventMask, NSView};
use objc2_foundation::NSObjectProtocol;

use super::delegates::KaganWebView;
use super::input::{keyboard_in_page, keystroke_from_event, modifiers};

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = ()]
    pub(super) struct KaganWebViewHost;

    impl KaganWebViewHost {
        #[unsafe(method(keyDown:))]
        fn key_down(&self, _event: &NSEvent) {}
    }

    unsafe impl NSObjectProtocol for KaganWebViewHost {}
);

impl KaganWebViewHost {
    pub(super) fn new(mtm: MainThreadMarker, webview: &KaganWebView) -> Retained<Self> {
        let host = mtm.alloc::<Self>().set_ivars(());
        let frame = objc2_foundation::NSRect::new(
            objc2_foundation::NSPoint::new(0., 0.),
            objc2_foundation::NSSize::new(0., 0.),
        );
        // SAFETY: NSView initialization on the main thread.
        let host: Retained<Self> = unsafe { msg_send![super(host), initWithFrame: frame] };
        host.setAutoresizingMask(NSAutoresizingMaskOptions::ViewMinYMargin);
        webview.setFrame(frame);
        webview.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        host.addSubview(webview);
        host
    }
}

pub(super) struct PageKeys {
    monitor: Retained<AnyObject>,
}

impl Drop for PageKeys {
    fn drop(&mut self) {
        // SAFETY: the monitor came from addLocalMonitorForEventsMatchingMask:handler:.
        unsafe { NSEvent::removeMonitor(&self.monitor) };
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PageKeyAction {
    PassThrough,
    Consumed,
    SendToWindow,
}

pub(crate) fn page_key_down_action(
    modifiers: gpui::Modifiers,
    handle_host_key: impl FnOnce() -> bool,
) -> PageKeyAction {
    let has_chord_mod = modifiers.platform || modifiers.control;
    if !has_chord_mod && !modifiers.function {
        return PageKeyAction::PassThrough;
    }
    if handle_host_key() {
        return PageKeyAction::Consumed;
    }
    if modifiers.function && !has_chord_mod {
        return PageKeyAction::SendToWindow;
    }
    PageKeyAction::PassThrough
}

pub(super) fn forward_key_down(page: Retained<KaganWebView>) -> Option<PageKeys> {
    let block = block2::RcBlock::new(move |event: std::ptr::NonNull<NSEvent>| -> *mut NSEvent {
        // SAFETY: AppKit passes a valid event and runs local monitors on the main thread.
        let ns_event = unsafe { event.as_ref() };
        if handle_page_key_down(&page, ns_event) {
            std::ptr::null_mut()
        } else {
            event.as_ptr()
        }
    });
    // SAFETY: the handler runs on the main thread and returns either the event or null.
    let monitor = unsafe {
        NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::KeyDown, &block)
    }?;
    Some(PageKeys { monitor })
}

fn handle_page_key_down(page: &KaganWebView, event: &NSEvent) -> bool {
    let Some(mtm) = MainThreadMarker::new() else {
        return false;
    };
    let Some(window) = page.window() else {
        return false;
    };
    if !window.isKeyWindow() || !keyboard_in_page(page) {
        return false;
    }
    if let Some(event_window) = event.window(mtm)
        && !std::ptr::eq(Retained::as_ptr(&event_window), Retained::as_ptr(&window))
    {
        return false;
    }
    match page_key_down_action(modifiers(event.modifierFlags()), || {
        let Some(handler) = page.ivars().host_key_handler.as_deref() else {
            return false;
        };
        keystroke_from_event(event).is_some_and(handler)
    }) {
        PageKeyAction::PassThrough => false,
        PageKeyAction::Consumed => true,
        PageKeyAction::SendToWindow => {
            window.sendEvent(event);
            true
        }
    }
}
