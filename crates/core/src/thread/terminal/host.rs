use std::time::Duration;

use kg_terminal::View;

use crate::workspace::WorkspaceHandle;

pub(crate) const EXIT_RECHECK: Duration = Duration::from_millis(50);
pub(in crate::thread) const COLS: u16 = 80;
pub(in crate::thread) const ROWS: u16 = 24;

pub(in crate::thread) fn wake_sender(
    handle: &WorkspaceHandle,
) -> Option<async_channel::Sender<()>> {
    handle.read(|workspace, _| workspace.watch.tx.clone()).ok()
}

pub(crate) fn wake_on(view: &View, wake: async_channel::Sender<()>) {
    view.on_wake(move || {
        let _ = wake.try_send(());
    });
}

#[cfg(not(unix))]
pub(in crate::thread) fn utf8_locale() -> Option<String> {
    None
}

#[cfg(unix)]
pub(in crate::thread) fn utf8_locale() -> Option<String> {
    static INSTALLED: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    if ["LC_ALL", "LC_CTYPE", "LANG"]
        .iter()
        .any(|key| std::env::var(key).is_ok_and(|value| is_utf8(&value)))
    {
        return None;
    }
    INSTALLED.get_or_init(installed_utf8_locale).clone()
}

#[expect(
    clippy::disallowed_types,
    reason = "temporary W0-B allowlist: std::process::Command call sites are cleaned up in W1 and W2"
)]
#[cfg(unix)]
fn installed_utf8_locale() -> Option<String> {
    let output = std::process::Command::new("locale")
        .arg("-a")
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let locales = String::from_utf8_lossy(&output.stdout);
    let preferred = if cfg!(target_os = "macos") {
        "en_US"
    } else {
        "C"
    };
    locales
        .lines()
        .find(|locale| {
            locale
                .split('.')
                .next()
                .is_some_and(|name| name.eq_ignore_ascii_case(preferred))
                && is_utf8(locale)
        })
        .or_else(|| locales.lines().find(|locale| is_utf8(locale)))
        .map(str::to_owned)
}

#[cfg(unix)]
fn is_utf8(locale: &str) -> bool {
    locale
        .to_ascii_lowercase()
        .replace('-', "")
        .contains("utf8")
}
