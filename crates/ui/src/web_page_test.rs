use super::*;

#[test]
fn a_page_reports_a_committed_load() {
    let mark = LoadMark::opening();
    assert!(!committed(&mark), "nothing has arrived yet");
    // What kg-webview's `Started` event stores: the request WebKit's `Committed` answers.
    mark.started.store(mark.armed.load(Relaxed), Relaxed);
    assert!(committed(&mark), "a committed load is reported");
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
    assert!(!other.contains("WebView2 Runtime"));
    let x11 = failure("WebView on Linux requires an X11 window; start the application");
    assert!(x11.contains("DISPLAY"));
    assert!(x11.contains("GDK_BACKEND"));
    assert!(!x11.contains("could not open"));
}

#[test]
fn browser_profile_is_stable_inside_data() {
    let data = tempfile::tempdir().expect("temp data");
    let first = browser_profile_dir(data.path());
    let second = browser_profile_dir(data.path());
    assert_eq!(
        first, second,
        "the browser keeps one profile across restarts"
    );
    assert!(first.starts_with(data.path()));
    assert_eq!(
        first.file_name().and_then(|name| name.to_str()),
        Some("browser-profile")
    );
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

// TestAppContext never calls fast::app_borrow::track_app, so app_is_borrowed() is always false
// here; the wiring in build_view is covered only by review.
#[test]
fn a_host_key_while_the_app_is_borrowed_is_left_to_the_page() {
    let mut dispatched = false;
    let handled = unborrowed_host_key(true, || {
        dispatched = true;
        true
    });
    assert!(!handled, "a borrowed app handled the page's key");
    assert!(
        !dispatched,
        "the host key handler re-entered the app while it was borrowed"
    );
    assert!(unborrowed_host_key(false, || true));
    assert!(!unborrowed_host_key(false, || false));
}

#[gpui_kit::test]
fn evict_oldest_by_zero_limit_on_empty_pool_is_a_noop(cx: &mut gpui_kit::TestAppContext) {
    cx.update(|cx| {
        let mut pool: WebViewPool<String, ()> = WebViewPool::default();
        pool.evict_oldest_by(0, |_| 0, cx);
        assert!(pool.pages.is_empty());
    });
}

#[gpui_kit::test]
fn a_full_pool_evicts_the_oldest_shown_page(cx: &mut gpui_kit::TestAppContext) {
    cx.update(|cx| {
        let mut pool: WebViewPool<String, u64> = WebViewPool::default();
        for (key, seen) in [("a", 4), ("b", 2), ("c", 5), ("d", 1)] {
            pool.save(
                None,
                Held {
                    key: key.into(),
                    view: None,
                    note: None,
                    meta: seen,
                },
            );
        }
        pool.evict_oldest_by(MAX_LIVE_PAGES, |page| page.meta, cx);
        pool.save(
            None,
            Held {
                key: "e".into(),
                view: None,
                note: None,
                meta: 6,
            },
        );
        assert_eq!(pool.pages.len(), MAX_LIVE_PAGES);
        let keys: Vec<&str> = pool.pages.iter().map(|page| page.key.as_str()).collect();
        assert_eq!(
            keys,
            ["a", "b", "c", "e"],
            "the page shown longest ago is the one evicted"
        );
    });
}
