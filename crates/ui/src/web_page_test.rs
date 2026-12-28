#![expect(
    clippy::disallowed_methods,
    reason = "temporary W0-B allowlist: UI filesystem and process call sites are cleaned up in W5"
)]
use super::*;

impl WebPage {
    pub(super) fn native(&self) -> &Entity<kg_webview::WebView> {
        self.view.as_ref().expect("a native web page")
    }

    pub(crate) fn fake() -> Self {
        let (loads, finished) = async_channel::unbounded();
        let (_events, events) = async_channel::unbounded();
        Self {
            view: None,
            fake_url: String::new(),
            loads,
            finished,
            mark: Arc::new(LoadMark::opening()),
            events,
        }
    }

    pub(crate) fn set_fake_url(&mut self, url: &str) {
        self.fake_url = url.to_owned();
    }

    pub(crate) fn url(&self, cx: &App) -> String {
        self.view
            .as_ref()
            .map_or_else(|| self.fake_url.clone(), |view| view.read(cx).url())
    }
}

#[gpui::test]
fn a_page_paints_the_theme_ground_until_its_content_arrives(cx: &mut gpui::TestAppContext) {
    let _data = crate::tests::kagan::theme_only(cx);
    cx.update(|cx| {
        crate::theme::follow_system(kg_kit::component::ThemeMode::Dark, cx);
        let dark = page_background(cx);
        let dark_palette = crate::theme::ThemeState::global(cx)
            .read(cx)
            .palette
            .clone();
        let [_, red, green, blue] = dark_palette.bg.rgb().to_be_bytes();
        assert_eq!(dark, [red, green, blue, u8::MAX]);
        assert_eq!(
            private_builder(
                WebSurfaceKind::PluginPanel,
                kg_webview::WebViewBuilder::new(),
                cx
            )
            .configured_background(),
            Some(dark)
        );
        assert_eq!(
            private_builder(
                WebSurfaceKind::Prototype,
                kg_webview::WebViewBuilder::new(),
                cx
            )
            .configured_background(),
            Some([0, 0, 0, 0])
        );
        assert_eq!(
            private_builder(
                WebSurfaceKind::PluginPanel,
                kg_webview::WebViewBuilder::new(),
                cx
            )
            .with_transparent(true)
            .configured_background(),
            Some([0, 0, 0, 0])
        );
        assert_eq!(
            browser_builder(
                kg_webview::WebViewBuilder::new(),
                std::path::Path::new("/tmp/browser-profile")
            )
            .configured_background(),
            None
        );

        crate::theme::follow_system(kg_kit::component::ThemeMode::Light, cx);
        let light = page_background(cx);
        assert_ne!(light, dark);
        assert_eq!(
            private_builder(
                WebSurfaceKind::PluginPanel,
                kg_webview::WebViewBuilder::new(),
                cx
            )
            .configured_background(),
            Some(light)
        );
    });
}

#[test]
fn a_finished_load_reports_the_committed_epoch() {
    let mark = LoadMark::opening();
    let (sender, receiver) = async_channel::bounded(4);
    assert!(!committed(&mark), "nothing has arrived yet");
    report_load(kg_webview::PageLoadEvent::Finished, &mark, &sender);
    assert_eq!(
        receiver.try_recv(),
        Ok(0),
        "a finish before a start has no epoch"
    );
    report_load(kg_webview::PageLoadEvent::Started, &mark, &sender);
    assert!(committed(&mark), "a committed load is reported");
    report_load(kg_webview::PageLoadEvent::Finished, &mark, &sender);
    assert_eq!(
        receiver.try_recv(),
        Ok(1),
        "the committed load's epoch is reported"
    );
    mark.armed.fetch_add(1, Relaxed);
    assert_eq!(mark.armed.load(Relaxed), 2);
    report_load(kg_webview::PageLoadEvent::Started, &mark, &sender);
    report_load(kg_webview::PageLoadEvent::Finished, &mark, &sender);
    assert_eq!(
        receiver.try_recv(),
        Ok(2),
        "a later load reports its own epoch"
    );
}

#[test]
fn a_failed_load_reports_the_committed_epoch() {
    let mark = LoadMark::opening();
    let (sender, receiver) = async_channel::bounded(4);
    report_load(kg_webview::PageLoadEvent::Started, &mark, &sender);
    report_load(kg_webview::PageLoadEvent::Failed, &mark, &sender);
    assert_eq!(receiver.try_recv(), Ok(1));
}

#[test]
fn a_missing_runtime_names_the_download() {
    let message = failure(&format!(
        "creating the environment failed: {}",
        hresult("80070002")
    ));
    assert!(message.contains("WebView2 Runtime"));
    assert!(message.contains("https://developer.microsoft.com/microsoft-edge/webview2/"));
    let other = failure("the window is gone");
    assert!(other.contains("could not open"));
    assert!(
        !other.contains("the window is gone"),
        "raw OS text reached the window: {other}"
    );
    assert!(!other.contains("WebView2 Runtime"));
    let x11 = failure("WebView on Linux requires an X11 window; start the application");
    assert!(x11.contains("DISPLAY"));
    assert!(x11.contains("GDK_BACKEND"));
    assert!(!x11.contains("could not open"));
}

#[test]
fn browser_profile_is_persistent_while_pages_are_temporary() {
    let data = tempfile::tempdir().expect("temp data");
    let profile = browser_profile_dir(data.path());
    let first = page_dir(data.path()).expect("page dir");
    let second = page_dir(data.path()).expect("page dir");
    assert_ne!(first, second, "each page gets its own temporary folder");
    assert_ne!(profile, first);
    assert_ne!(profile, second);
    let _ = std::fs::remove_dir_all(first);
    let _ = std::fs::remove_dir_all(second);
}

#[test]
fn webview_files_stay_inside_kagan_data() {
    let data = tempfile::tempdir().expect("temp data");
    let stale = data.path().join("page-stale");
    std::fs::create_dir_all(&stale).expect("stale page dir");
    std::fs::write(stale.join("lock"), b"x").expect("stale file");
    SWEPT.store(false, std::sync::atomic::Ordering::SeqCst);
    let path = page_dir(data.path()).expect("page dir");
    assert!(path.starts_with(data.path()));
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("");
    assert!(name.starts_with("page-"));
    assert!(
        !stale.exists(),
        "abandoned page dirs are removed on restart"
    );
    let _ = std::fs::remove_dir_all(path);
}

#[test]
fn sweeping_page_dirs_keeps_the_browser_profile() {
    let data = tempfile::tempdir().expect("temp data");
    let stale = data.path().join("page-stale");
    std::fs::create_dir_all(&stale).expect("stale page dir");
    let profile = browser_profile_dir(data.path());
    std::fs::create_dir_all(&profile).expect("browser profile dir");
    std::fs::write(profile.join("Cookies"), b"jar").expect("sentinel");
    SWEPT.store(false, std::sync::atomic::Ordering::SeqCst);
    let path = page_dir(data.path()).expect("page dir");
    assert!(!stale.exists(), "abandoned page dirs are swept");
    assert_eq!(
        std::fs::read(profile.join("Cookies")).expect("sentinel read"),
        b"jar",
        "sweeping keeps the persistent browser profile intact"
    );
    let _ = std::fs::remove_dir_all(path);
}

#[gpui::test]
fn covering_one_window_leaves_another_uncovered(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        let first = gpui::WindowId::from(1);
        let second = gpui::WindowId::from(2);
        set_covered(first, true, cx);
        set_covered(second, true, cx);
        set_covered(first, false, cx);
        assert!(!window_covered(first, cx));
        assert!(window_covered(second, cx));
        set_covered(second, false, cx);
        assert!(!window_covered(second, cx));
    });
}

#[gpui::test]
fn evict_oldest_on_an_empty_pool_is_a_noop(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        let mut pool: WebViewPool<String, ()> = WebViewPool::default();
        let removed = pool.evict_oldest(0, |_| 0, |_| true, |_| true, cx);
        assert!(removed.is_empty());
        assert!(pool.pages.is_empty());
    });
}

#[gpui::test]
fn a_full_pool_evicts_the_oldest_hidden_page_through_the_one_rule(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        // meta: (seen, live, shown)
        let mut pool: WebViewPool<String, (u64, bool, bool)> = WebViewPool::default();
        for (key, seen, live, shown) in [
            ("a", 4, true, true),
            ("b", 2, true, false),
            ("c", 5, true, true),
            ("d", 1, true, false),
            ("e", 0, true, true),
        ] {
            pool.save(
                None,
                Held {
                    key: key.into(),
                    state: if live {
                        WebSurfaceState::simulated(false)
                    } else {
                        WebSurfaceState::failed(String::new(), false)
                    },
                    meta: (seen, live, shown),
                },
            );
        }
        let removed = pool.evict_oldest(
            MAX_LIVE_PAGES,
            |page| page.meta.0,
            |page| page.meta.1,
            |page| page.meta.1 && !page.meta.2,
            cx,
        );
        assert_eq!(removed.len(), 1);
        assert_eq!(removed[0].key, "d", "the oldest hidden live page goes");
        let keys: Vec<&str> = pool.pages.iter().map(|page| page.key.as_str()).collect();
        assert_eq!(keys, ["a", "b", "c", "e"]);
    });
}

#[test]
fn the_console_script_keeps_a_bounded_ring_buffer() {
    let script = super::browser_events::CONSOLE_SCRIPT;
    for needle in [
        "Symbol.for(\"kagan.browser.console\")",
        "MAX_ENTRIES = 200",
        "MAX_TEXT = 2000",
        "[\"log\", \"info\", \"warn\", \"error\"]",
        "addEventListener(\"error\"",
        "unhandledrejection",
        "entries.splice",
        "entries.length = 0",
    ] {
        assert!(script.contains(needle), "{needle}");
    }
    assert!(
        !script.contains("window.onerror"),
        "the page's handler stays untouched"
    );
}

#[test]
fn the_passkey_script_wraps_public_key_ceremonies_and_reports_failures() {
    let script = super::browser_events::PASSKEY_SCRIPT;
    assert!(script.contains(r#"["get", "create"]"#));
    assert!(script.contains("options.publicKey"));
    assert!(script.contains("kagan:passkey-blocked"));
    assert!(script.contains("window.ipc.postMessage"));
    assert!(script.contains("original.apply(this, arguments)"));
    assert_eq!(
        super::browser_events::event_from_ipc("kagan:passkey-blocked\n"),
        Some(crate::web_page::BrowserEvent::PasskeyBlocked)
    );
    assert_eq!(super::browser_events::event_from_ipc("other"), None);
}
