#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|arg| arg == "--list") {
        if !args.iter().any(|arg| arg == "--ignored") {
            use std::io::Write as _;
            let _ = writeln!(
                std::io::stdout(),
                "macos_webview_arrows_and_clipboard_do_not_leak_characters: test"
            );
        }
        return;
    }
    if std::env::var_os("CI").is_none() && std::env::var_os("RUN_MACOS_GUI_TESTS").is_none() {
        use std::io::Write as _;
        let _ = writeln!(
            std::io::stderr(),
            "macos_webview_keys: skipped locally (set RUN_MACOS_GUI_TESTS=1 or CI=1 to open a real window)"
        );
        return;
    }
    macos::run();
}

#[cfg(target_os = "macos")]
mod macos {
    use std::cell::Cell;
    use std::rc::Rc;
    use std::time::Duration;

    use gpui::{
        AppContext as _, Entity, Focusable, IntoElement, KeyBinding, Menu, MenuItem, OsAction,
        ParentElement as _, Render, Styled as _, WindowBounds, WindowHandle, WindowOptions, bounds,
        div, point, px, size,
    };
    use kg_webview::{Copy, Cut, PageLoadEvent, Paste, SelectAll, WebView, WebViewBuilder};
    use objc2::{MainThreadMarker, class, msg_send, rc::Retained, runtime::AnyObject};
    use objc2_app_kit::{NSEvent, NSEventModifierFlags, NSEventType, NSView};
    use objc2_foundation::{NSPoint, NSString};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    const SHIFT: u64 = 0x0002_0000;
    const ALT: u64 = 0x0008_0000;
    const PRIVATE_SOURCE_STATE_ID: i32 = -1;
    const READ_INPUT: &str = "(() => { const el = document.getElementById('t'); return Array.from(el.value).map(c => c.codePointAt(0).toString(16)).join(',') + '|' + el.selectionStart + '|' + el.selectionEnd; })()";

    fn must<T, E: std::fmt::Display>(result: Result<T, E>, label: &str) -> T {
        match result {
            Ok(value) => value,
            Err(error) => panic!("{label}: {error}"),
        }
    }

    fn some<T>(option: Option<T>, label: &str) -> T {
        match option {
            Some(value) => value,
            None => panic!("{label}: missing value"),
        }
    }

    struct Host {
        webview: Entity<WebView>,
    }

    impl Render for Host {
        fn render(
            &mut self,
            _window: &mut gpui::Window,
            _cx: &mut gpui::Context<Self>,
        ) -> impl IntoElement {
            div().size_full().child(self.webview.clone())
        }
    }

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGEventCreateKeyboardEvent(
            source: *const std::ffi::c_void,
            virtual_key: u16,
            key_down: bool,
        ) -> *mut std::ffi::c_void;
        fn CGEventGetFlags(event: *const std::ffi::c_void) -> u64;
        fn CGEventSetFlags(event: *mut std::ffi::c_void, flags: u64);
        fn CGEventKeyboardSetUnicodeString(
            event: *mut std::ffi::c_void,
            string_length: usize,
            unicode_string: *const u16,
        );
        fn CGEventSourceCreate(state_id: i32) -> *mut std::ffi::c_void;
        fn CFRelease(cf: *const std::ffi::c_void);
    }

    fn cg_key_event(virtual_key: u16, flags: u64, unicode: Option<char>) -> Retained<NSEvent> {
        // SAFETY: CoreGraphics event creation/release and NSEvent conversion run on the main thread.
        unsafe {
            let source = CGEventSourceCreate(PRIVATE_SOURCE_STATE_ID);
            let cg = CGEventCreateKeyboardEvent(source, virtual_key, true);
            assert!(!cg.is_null(), "CGEventCreateKeyboardEvent returned null");
            if flags != 0 {
                let current = CGEventGetFlags(cg);
                CGEventSetFlags(cg, current | flags);
            }
            if let Some(ch) = unicode {
                let mut buf = [0u16; 2];
                let encoded = ch.encode_utf16(&mut buf);
                CGEventKeyboardSetUnicodeString(cg, encoded.len(), encoded.as_ptr());
            }
            let event: Option<Retained<NSEvent>> = msg_send![class!(NSEvent), eventWithCGEvent: cg];
            CFRelease(cg);
            if !source.is_null() {
                CFRelease(source);
            }
            some(event, "NSEvent from CGEvent")
        }
    }

    fn cmd_key_event(window_number: isize, key: &str, key_code: u16) -> Retained<NSEvent> {
        let chars = NSString::from_str(key);
        some(
            NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
                NSEventType::KeyDown,
                NSPoint::new(0.0, 0.0),
                NSEventModifierFlags::Command,
                0.0,
                window_number,
                None,
                &chars,
                &chars,
                false,
                key_code,
            ),
            "create command NSEvent",
        )
    }

    fn send_app_event(event: &NSEvent) {
        // SAFETY: sharedApplication and sendEvent: are invoked on the macOS main thread.
        unsafe {
            let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
            let _: () = msg_send![app, sendEvent: event];
        }
    }

    fn assert_clean_value(label: &str, value: &str, expected: &str) {
        for ch in value.chars() {
            let code = u32::from(ch);
            assert!(
                !(0xF700..=0xF8FF).contains(&code),
                "{label}: leaked AppKit function-key char U+{code:04X} in {value:?}"
            );
            assert!(
                !ch.is_control(),
                "{label}: leaked control char U+{code:04X} in {value:?}"
            );
        }
        assert_eq!(value, expected, "{label}: unexpected input value");
    }

    async fn eval_js(webview: &Entity<WebView>, script: &str, cx: &mut gpui::AsyncApp) -> String {
        let (tx, rx) = async_channel::bounded::<String>(1);
        let script = script.to_owned();
        cx.update(|cx| {
            must(
                webview
                    .read(cx)
                    .evaluate_script_with_callback(&script, move |value| {
                        let _ = tx.try_send(value);
                    }),
                "evaluate_script_with_callback",
            );
        });
        must(rx.recv().await, "JS callback")
    }

    fn parse_input_state(raw: &str) -> (String, usize, usize) {
        let inner = raw.trim().trim_matches('"');
        let mut parts = inner.split('|');
        let hex_codes = some(parts.next(), "hex codes");
        let start: usize = must(some(parts.next(), "start").parse(), "start usize");
        let end: usize = must(some(parts.next(), "end").parse(), "end usize");
        let value: String = if hex_codes.is_empty() {
            String::new()
        } else {
            hex_codes
                .split(',')
                .map(|hex| {
                    let code = must(u32::from_str_radix(hex, 16), "hex codepoint");
                    some(char::from_u32(code), "valid char")
                })
                .collect()
        };
        (value, start, end)
    }

    async fn send_and_read(
        webview: &Entity<WebView>,
        event: &NSEvent,
        cx: &mut gpui::AsyncApp,
    ) -> (String, usize, usize) {
        send_app_event(event);
        cx.background_executor()
            .timer(Duration::from_millis(100))
            .await;
        parse_input_state(&eval_js(webview, READ_INPUT, cx).await)
    }

    async fn activate_and_focus(
        window_handle: WindowHandle<Host>,
        cx: &mut gpui::AsyncApp,
    ) -> (Entity<WebView>, isize) {
        let (webview, window_number) = must(
            window_handle.update(cx, |host, window, _cx| {
                let raw = must(window.window_handle(), "window handle").as_raw();
                let ns_view = match raw {
                    RawWindowHandle::AppKit(handle) => handle.ns_view.as_ptr().cast::<NSView>(),
                    _ => panic!("expected AppKit window"),
                };
                // SAFETY: AppKit window activation runs on the main thread for a live NSView.
                let ns_win = some(unsafe { (*ns_view).window() }, "ns_window");
                // SAFETY: NSApplication activation runs on the main thread.
                unsafe {
                    let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
                    let _: bool = msg_send![app, setActivationPolicy: 0isize];
                    let _: () = msg_send![app, activateIgnoringOtherApps: true];
                }
                ns_win.makeKeyAndOrderFront(None);
                (host.webview.clone(), ns_win.windowNumber())
            }),
            "activate window",
        );

        cx.background_executor()
            .timer(Duration::from_millis(300))
            .await;

        must(
            window_handle.update(cx, |host, window, cx| {
                let fh = host.webview.read(cx).focus_handle(cx);
                window.focus(&fh, cx);
                must(host.webview.read(cx).focus(), "focus webview");
            }),
            "focus webview",
        );

        let _ = eval_js(
            &webview,
            "(() => { const el = document.getElementById('t'); el.focus(); return document.activeElement.id; })()",
            cx,
        )
        .await;
        (webview, window_number)
    }

    async fn exercise_input_keys(
        webview: &Entity<WebView>,
        window_number: isize,
        host_hits: &Cell<usize>,
        cx: &mut gpui::AsyncApp,
    ) {
        for (vk, ch) in [(11u16, 'b'), (37, 'l'), (0, 'a')] {
            send_app_event(&cg_key_event(vk, 0, Some(ch)));
            cx.background_executor()
                .timer(Duration::from_millis(60))
                .await;
        }
        let (typed, s, e) = parse_input_state(&eval_js(webview, READ_INPUT, cx).await);
        assert_clean_value("typed bla", &typed, "bla");
        assert_eq!((s, e), (3, 3));

        for (label, event, expected_range) in [
            ("left@3", cg_key_event(123, 0, None), (2, 2)),
            ("right@2", cg_key_event(124, 0, None), (3, 3)),
            ("right@3", cg_key_event(124, 0, None), (3, 3)),
            ("shift+left", cg_key_event(123, SHIFT, None), (2, 3)),
            ("alt+left", cg_key_event(123, ALT, None), (0, 0)),
            ("left@0", cg_key_event(123, 0, None), (0, 0)),
        ] {
            let (v, s, e) = send_and_read(webview, &event, cx).await;
            assert_clean_value(label, &v, &typed);
            assert_eq!(
                (s, e),
                expected_range,
                "{label}: unexpected caret/selection"
            );
        }

        for event in [
            cmd_key_event(window_number, "a", 0),
            cmd_key_event(window_number, "c", 8),
            cg_key_event(124, 0, None),
            cmd_key_event(window_number, "v", 9),
        ] {
            send_app_event(&event);
            cx.background_executor()
                .timer(Duration::from_millis(100))
                .await;
        }
        let doubled = format!("{typed}{typed}");
        let (v, s, e) = parse_input_state(&eval_js(webview, READ_INPUT, cx).await);
        assert_clean_value("cmd+a/c/v", &v, &doubled);
        assert_eq!((s, e), (6, 6));

        let (v, _, _) = send_and_read(webview, &cmd_key_event(window_number, "0", 29), cx).await;
        assert_clean_value("cmd+0 host chord", &v, &doubled);
        assert_eq!(host_hits.get(), 1, "host chord must reach host_key_handler");
    }

    pub(super) fn run() {
        let _mtm = some(MainThreadMarker::new(), "must run on macOS main thread");
        let app = gpui::Application::with_platform(gpui_fast_platform::current_platform(false));
        let host_hits = Rc::new(Cell::new(0usize));
        let host_hits_check = Rc::clone(&host_hits);

        app.run(move |cx| {
            cx.bind_keys([
                KeyBinding::new("cmd-x", Cut, Some("Input")),
                KeyBinding::new("cmd-c", Copy, Some("Input")),
                KeyBinding::new("cmd-v", Paste, Some("Input")),
                KeyBinding::new("cmd-a", SelectAll, Some("Input")),
            ]);
            cx.set_menus(vec![Menu {
                name: "Edit".into(),
                items: vec![
                    MenuItem::os_action("Cut", Cut, OsAction::Cut),
                    MenuItem::os_action("Copy", Copy, OsAction::Copy),
                    MenuItem::os_action("Paste", Paste, OsAction::Paste),
                    MenuItem::os_action("Select All", SelectAll, OsAction::SelectAll),
                ],
                disabled: false,
            }]);

            let (loaded_tx, loaded_rx) = async_channel::bounded::<()>(1);
            let html = r#"<!doctype html><html><body><input id="t" type="text" value="" spellcheck="false" autocomplete="off" autocorrect="off" autocapitalize="off"></body></html>"#;
            let host_hits = Rc::clone(&host_hits);

            let window_task = cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds(
                        point(px(100.0), px(100.0)),
                        size(px(400.0), px(300.0)),
                    ))),
                    ..Default::default()
                },
                move |window, cx| {
                    let builder = WebViewBuilder::new()
                        .with_html(html)
                        .with_host_key_handler(move |keystroke| {
                            if keystroke.modifiers.platform && keystroke.key == "0" {
                                host_hits.set(host_hits.get() + 1);
                                return true;
                            }
                            false
                        })
                        .with_on_page_load_handler(move |event, _| {
                            if event == PageLoadEvent::Finished {
                                let _ = loaded_tx.try_send(());
                            }
                        });
                    let webview = must(WebView::build(builder, window, cx), "build webview");
                    let webview = cx.new(|_| webview);
                    cx.new(|_| Host { webview })
                },
            );

            let host_hits_check = Rc::clone(&host_hits_check);
            cx.spawn(async move |cx| {
                let window_handle = must(window_task.await, "open window");
                let _ = loaded_rx.recv().await;
                cx.background_executor()
                    .timer(Duration::from_millis(200))
                    .await;
                let (webview, window_number) = activate_and_focus(window_handle, cx).await;
                exercise_input_keys(&webview, window_number, &host_hits_check, cx).await;
                std::process::exit(0);
            })
            .detach();
        });
    }
}
