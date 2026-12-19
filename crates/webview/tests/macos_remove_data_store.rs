#[cfg(target_os = "macos")]
fn main() {
    if std::env::args().any(|arg| arg == "--list") {
        if !std::env::args().any(|arg| arg == "--ignored") {
            let _ = std::io::Write::write_all(
                &mut std::io::stdout(),
                b"remove_data_store_before_any_webview_does_not_crash: test\n",
            );
        }
        return;
    }
    macos::run();
}

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
mod macos {
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use objc2_foundation::{NSDate, NSRunLoop};

    pub(super) fn run() {
        let (tx, rx) = mpsc::channel();
        kg_webview::remove_data_store(&[0x42; 16], move |result| {
            let _ = tx.send(result);
        });

        let deadline = Instant::now() + Duration::from_secs(5);
        let run_loop = NSRunLoop::mainRunLoop();
        loop {
            if let Ok(result) = rx.try_recv() {
                assert!(
                    result.is_ok(),
                    "remove_data_store failed before any webview existed: {result:?}"
                );
                return;
            }
            assert!(
                Instant::now() < deadline,
                "remove_data_store completion handler never fired"
            );
            let until = NSDate::dateWithTimeIntervalSinceNow(0.05);
            run_loop.runUntilDate(&until);
        }
    }
}
