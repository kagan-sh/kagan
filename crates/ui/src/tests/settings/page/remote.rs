use std::sync::{Arc, Mutex};

use gpui::TestAppContext;

use super::aria_label;
use crate::remote::{RemoteControl, RemoteDevice, RemoteHostEntry, RemoteStatus};
use crate::tests::kagan::{
    click, disabled, open_settings, open_then, present, value_of, wait_until,
};

#[derive(Default)]
struct Calls {
    enabled: Vec<bool>,
    refreshed: usize,
    confirmed: usize,
    revoked: Vec<String>,
    paired: Vec<(String, String)>,
    connected: Vec<String>,
    removed: Vec<String>,
}

struct MockRemote {
    state: Arc<Mutex<RemoteStatus>>,
    calls: Arc<Mutex<Calls>>,
}

impl RemoteControl for MockRemote {
    fn status(&self) -> RemoteStatus {
        self.state.lock().unwrap().clone()
    }

    fn set_enabled(&self, enabled: bool) -> RemoteStatus {
        let mut calls = self.calls.lock().unwrap();
        calls.enabled.push(enabled);
        let mut state = self.state.lock().unwrap();
        state.enabled = enabled;
        if enabled {
            state.endpoint = Some("192.0.2.10:8766".into());
        } else {
            state.endpoint = None;
            state.pairing_uri = None;
            state.pairing_code = None;
            state.pending_device_id = None;
            state.pending_fingerprint = None;
        }
        state.clone()
    }

    fn refresh_pairing(&self) -> RemoteStatus {
        self.calls.lock().unwrap().refreshed += 1;
        let mut state = self.state.lock().unwrap();
        state.pairing_uri = Some("kagan://pair?h=host&t=00&e=192.0.2.10:8766".into());
        state.pairing_code = Some("123456".into());
        state.error = None;
        state.clone()
    }

    fn confirm_pairing(&self) -> RemoteStatus {
        self.calls.lock().unwrap().confirmed += 1;
        let mut state = self.state.lock().unwrap();
        state.pairing_uri = None;
        state.pairing_code = None;
        state.pending_device_id = None;
        state.pending_fingerprint = None;
        state.clone()
    }

    fn revoke_device(&self, device_id: &str) -> RemoteStatus {
        self.calls
            .lock()
            .unwrap()
            .revoked
            .push(device_id.to_owned());
        let mut state = self.state.lock().unwrap();
        state.devices.retain(|device| device.id != device_id);
        state.clone()
    }

    fn pair_remote(&self, uri: &str, alias: &str) -> RemoteStatus {
        self.calls
            .lock()
            .unwrap()
            .paired
            .push((uri.to_owned(), alias.to_owned()));
        let mut state = self.state.lock().unwrap();
        state.remote_hosts.push(RemoteHostEntry {
            alias: alias.to_owned(),
            host_id: "kg1_host".into(),
            endpoint: "192.0.2.10:8766".into(),
        });
        state.clone()
    }

    fn remove_remote(&self, alias: &str) -> RemoteStatus {
        self.calls.lock().unwrap().removed.push(alias.to_owned());
        let mut state = self.state.lock().unwrap();
        state.remote_hosts.retain(|host| host.alias != alias);
        state.clone()
    }

    fn connect_remote(&self, alias: &str) -> Result<(), String> {
        self.calls.lock().unwrap().connected.push(alias.to_owned());
        Ok(())
    }
}

fn mount(
    cx: &mut TestAppContext,
    status: RemoteStatus,
) -> (
    tempfile::TempDir,
    Arc<Mutex<RemoteStatus>>,
    Arc<Mutex<Calls>>,
) {
    let state = Arc::new(Mutex::new(status));
    let calls = Arc::new(Mutex::new(Calls::default()));
    let shared_state = Arc::clone(&state);
    let shared_calls = Arc::clone(&calls);
    let (_, window, data) = open_then(cx, move |cx| {
        crate::install_remote_control(
            cx,
            Arc::new(MockRemote {
                state: shared_state,
                calls: shared_calls,
            }),
        );
    });
    open_settings(cx, window);
    click(cx, window, "settings-section-remote");
    (data, state, calls)
}

fn enabled_status() -> RemoteStatus {
    RemoteStatus {
        enabled: true,
        endpoint: Some("192.0.2.10:8766".into()),
        ..RemoteStatus::default()
    }
}

fn pairing_status(
    pending_device_id: Option<&str>,
    pending_fingerprint: Option<&str>,
) -> RemoteStatus {
    RemoteStatus {
        pairing_uri: Some("kagan://pair?h=host&t=00&e=192.0.2.10:8766".into()),
        pairing_code: Some("123456".into()),
        pending_device_id: pending_device_id.map(str::to_owned),
        pending_fingerprint: pending_fingerprint.map(str::to_owned),
        ..enabled_status()
    }
}

#[gpui::test]
fn remote_settings_toggles_this_computer_and_generates_qr_and_copyable_link(
    cx: &mut TestAppContext,
) {
    let (_data, _state, calls) = mount(cx, RemoteStatus::default());
    let window = cx.windows()[0];
    let off_note =
        aria_label(cx, window, "setting-row-remote-host-toggle-note").unwrap_or_default();
    assert!(!off_note.contains("Noise IK"), "{off_note}");
    assert!(
        off_note.contains("Leave off if you only connect to remote servers."),
        "{off_note}"
    );
    assert_eq!(
        value_of(cx, window, "remote-host-enabled").as_deref(),
        Some("off")
    );
    click(cx, window, "remote-host-enabled");
    wait_until(cx, |cx| {
        value_of(cx, window, "remote-host-enabled").as_deref() == Some("on")
    });
    let on_note = aria_label(cx, window, "setting-row-remote-host-toggle-note").unwrap_or_default();
    assert!(on_note.contains("192.0.2.10:8766"), "{on_note}");
    assert!(!on_note.contains("Noise IK"), "{on_note}");
    assert_eq!(calls.lock().unwrap().enabled, vec![true]);
    click(cx, window, "remote-host-generate");
    wait_until(cx, |cx| present(cx, window, "remote-host-copy"));
    assert!(present(cx, window, "remote-host-qr"));
    assert_eq!(
        aria_label(cx, window, "remote-host-code").as_deref(),
        Some("123456")
    );
    assert_eq!(
        aria_label(cx, window, "setting-row-remote-host-pairing-note").as_deref(),
        Some("Scan the QR code on your phone or paste the link on another computer.")
    );
    assert!(!present(cx, window, "remote-host-approve"));
    assert!(present(cx, window, "remote-host-waiting"));
    click(cx, window, "remote-host-copy");
    let copied = cx
        .update(|cx| cx.read_from_clipboard())
        .and_then(|item| item.text());
    assert_eq!(
        copied.as_deref(),
        Some("kagan://pair?h=host&t=00&e=192.0.2.10:8766")
    );
    assert_eq!(
        aria_label(cx, window, "remote-host-copy").as_deref(),
        Some("Copied")
    );
    assert_eq!(calls.lock().unwrap().confirmed, 0);
}

#[gpui::test]
fn remote_approve_is_hidden_until_a_device_redeems_the_link(cx: &mut TestAppContext) {
    let (_, window, _data) = open_then(cx, {
        let status = pairing_status(None, None);
        move |cx| {
            let state = Arc::new(Mutex::new(status));
            let calls = Arc::new(Mutex::new(Calls::default()));
            crate::install_remote_control(cx, Arc::new(MockRemote { state, calls }));
        }
    });
    open_settings(cx, window);
    click(cx, window, "settings-section-remote");
    assert!(present(cx, window, "remote-host-qr"));
    assert_eq!(
        aria_label(cx, window, "remote-host-code").as_deref(),
        Some("123456")
    );
    assert!(present(cx, window, "remote-host-waiting"));
    assert!(present(cx, window, "remote-host-copy"));
    assert!(!present(cx, window, "remote-host-approve"));
}

#[gpui::test]
fn remote_settings_refresh_when_a_device_redeems_the_link(cx: &mut TestAppContext) {
    let (state, window, _data) = {
        let status = pairing_status(None, None);
        let shared = Arc::new(Mutex::new(status));
        let calls = Arc::new(Mutex::new(Calls::default()));
        let install_state = Arc::clone(&shared);
        let (_, window, data) = open_then(cx, move |cx| {
            crate::install_remote_control(
                cx,
                Arc::new(MockRemote {
                    state: install_state,
                    calls,
                }),
            );
        });
        open_settings(cx, window);
        click(cx, window, "settings-section-remote");
        (shared, window, data)
    };
    assert!(!present(cx, window, "remote-host-approve"));
    assert!(present(cx, window, "remote-host-waiting"));
    *state.lock().unwrap() = pairing_status(
        Some("kgd1_6efmivbq6ju7rsehkbbrd5vanx7c65mlee246up6mchm2zptkcowvzk3gy"),
        Some("00112233aabbccdd"),
    );
    wait_until(cx, |cx| present(cx, window, "remote-host-approve"));
    assert_eq!(disabled(cx, window, "remote-host-approve"), Some(false));
    assert!(present(cx, window, "remote-host-pending"));
    assert!(!present(cx, window, "remote-host-waiting"));
    assert_eq!(
        aria_label(cx, window, "setting-row-remote-host-pairing-note").as_deref(),
        Some(
            "Device 0011·2233 (kgd1_6efm…k3gy) requested access. Confirm it matches your device before approving."
        )
    );
    click(cx, window, "remote-host-approve");
    wait_until(cx, |cx| !present(cx, window, "remote-host-approve"));
    assert!(present(cx, window, "remote-host-generate"));
}

#[gpui::test]
fn remote_settings_lists_clean_paired_devices_and_revokes(cx: &mut TestAppContext) {
    let status = RemoteStatus {
        devices: vec![
            RemoteDevice {
                id: "kgd1_phone".into(),
                label: "iPhone".into(),
                scope: "operator".into(),
                fingerprint: "00112233aabbccdd".into(),
            },
            RemoteDevice {
                id: "kgd1_laptop".into(),
                label: "Laptop".into(),
                scope: "viewer".into(),
                fingerprint: "αβγδεζηθικλμ".into(),
            },
        ],
        ..enabled_status()
    };
    let (_data, _state, calls) = mount(cx, status);
    let window = cx.windows()[0];
    let phone_note =
        aria_label(cx, window, "setting-row-remote-device-kgd1_phone-note").unwrap_or_default();
    assert_eq!(phone_note, "Operator · 0011·2233");
    assert!(!phone_note.contains("kgd1_phone"), "{phone_note}");
    let laptop_note =
        aria_label(cx, window, "setting-row-remote-device-kgd1_laptop-note").unwrap_or_default();
    assert_eq!(laptop_note, "Viewer · αβγδ·εζηθ");
    click(cx, window, "remote-device-revoke-kgd1_phone");
    wait_until(cx, |cx| {
        !present(cx, window, "setting-row-remote-device-kgd1_phone")
    });
    assert_eq!(calls.lock().unwrap().revoked, vec!["kgd1_phone".to_owned()]);
    assert!(present(cx, window, "setting-row-remote-device-kgd1_laptop"));
}

#[gpui::test]
fn remote_settings_shows_linux_quickstart_and_manages_remote_hosts(cx: &mut TestAppContext) {
    let (_data, _state, calls) = mount(cx, RemoteStatus::default());
    let window = cx.windows()[0];
    assert!(present(cx, window, "setting-row-remote-hosts-linux-guide"));
    assert!(present(cx, window, "remote-docs-link"));
    click(cx, window, "remote-linux-copy");
    let copied = cx
        .update(|cx| cx.read_from_clipboard())
        .and_then(|item| item.text());
    assert_eq!(
        copied.as_deref(),
        Some("kg host install --listen 127.0.0.1:8766\nkg host pair --label \"my-mac\"")
    );
    assert_eq!(
        aria_label(cx, window, "remote-linux-copy").as_deref(),
        Some("Copied")
    );

    assert!(present(cx, window, "setting-row-remote-hosts-empty"));
    click(cx, window, "remote-host-uri");
    cx.simulate_input(window, "kagan://pair?h=host&t=00&e=192.0.2.10:8766");
    click(cx, window, "remote-host-alias");
    cx.simulate_input(window, "build-server");
    wait_until(cx, |cx| {
        disabled(cx, window, "remote-host-pair-submit") == Some(false)
    });
    click(cx, window, "remote-host-pair-submit");
    wait_until(cx, |cx| {
        present(cx, window, "setting-row-remote-host-build-server")
    });
    let paired = calls.lock().unwrap().paired.clone();
    assert_eq!(
        paired,
        vec![(
            "kagan://pair?h=host&t=00&e=192.0.2.10:8766".to_owned(),
            "build-server".to_owned()
        )]
    );
    let note =
        aria_label(cx, window, "setting-row-remote-host-build-server-note").unwrap_or_default();
    assert_eq!(note, "192.0.2.10:8766");
    assert!(!note.contains("kg1_host"), "{note}");
    click(cx, window, "remote-host-connect-build-server");
    assert_eq!(
        calls.lock().unwrap().connected,
        vec!["build-server".to_owned()]
    );
    click(cx, window, "remote-host-remove-build-server");
    wait_until(cx, |cx| {
        present(cx, window, "setting-row-remote-hosts-empty")
    });
    assert_eq!(
        calls.lock().unwrap().removed,
        vec!["build-server".to_owned()]
    );
}
