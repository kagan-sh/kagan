use std::path::Path;

use gpui::{AppContext as _, ElementId, TestAppContext};
use kg_core::Color;
use kg_core::Workspace;
use kg_domain::{Op, OpResult, PluginId, PluginOp};
use serde_json::json;

use super::{
    TIDE, aria_label, install_plugins, plugin_config, run_op, saved, tab_to, write_plugin,
};
use crate::tests::kagan::{
    click, focused_of, open, open_settings, open_with_plugins_then, present, role_of, run_shell,
    selected_of, set_preference, shows, value_of, wait_until,
};
use crate::tests::settings::open_plugin_section;

const PREFS: &str = "dev.test.prefs";

pub(in crate::tests) fn painted_bg(cx: &mut TestAppContext) -> Color {
    cx.update(|cx| crate::theme::ThemeState::global(cx).read(cx).palette.bg)
}

pub(in crate::tests) fn try_op(
    cx: &mut TestAppContext,
    op: Op,
) -> Result<OpResult, kg_domain::OpError> {
    let task = cx.update(|cx| Workspace::dispatch(op, cx));
    let result = cx.foreground_executor().block_test(task);
    cx.run_until_parked();
    result
}

pub(in crate::tests) const THEMES: &str = "dev.test.themes";

pub(in crate::tests) fn install_theme_plugin(data: &Path) {
    let themes = data.join("themes-plugin/themes");
    std::fs::create_dir_all(&themes).unwrap();
    let midnight = TIDE
        .replace("Tide", "Midnight")
        .replace("#f2f2f2", "#101010");
    std::fs::write(themes.join("midnight.json"), midnight).unwrap();
    write_plugin(
        data,
        "themes-plugin",
        &json!({
            "id": THEMES,
            "name": "Themes",
            "version": "1.0.0",
            "kagan": ">=0.27.0",
            "entry": "main.js",
            "powers": {},
            "themes": [{"id": "midnight", "file": "themes/midnight.json"}]
        }),
        "// @ts-check\nexport default class Plugin {}\n",
    );
}

#[gpui::test]
fn general_agent_note_is_one_line(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-general");
    let note = aria_label(cx, window, "setting-row-agent-integration-note").unwrap_or_default();
    assert_eq!(note, "Off keeps kagan’s tools out of the agents it starts.");
}

#[gpui::test]
fn close_leaves_settings_and_enter_on_the_page_does_not(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    open_settings(cx, window);
    cx.simulate_keystrokes(window, "enter");
    cx.run_until_parked();
    assert!(shows(cx, window, "settings-page"));
    tab_to(cx, window, "settings-close");
    cx.simulate_keystrokes(window, "enter");
    cx.run_until_parked();
    assert!(!shows(cx, window, "settings-page"));
    assert_eq!(cx.update(|cx| kagan.read(cx).shown_thread(cx)), Some(id));
}

#[gpui::test]
fn a_text_draft_waits_for_enter_and_revert_puts_the_saved_value_back(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_plugins);
    cx.run_until_parked();
    open_plugin_section(cx, window, PREFS);
    let field = format!("plugin-text-{PREFS}/label");
    click(cx, window, &field);
    cx.simulate_input(window, "!");
    cx.run_until_parked();
    assert_eq!(plugin_config(cx, "label"), json!("hi"));
    assert_eq!(
        aria_label(cx, window, "setting-row-dev.test.prefs/label-note").as_deref(),
        Some("Enter saves.")
    );
    assert!(shows(cx, window, "setting-revert-dev.test.prefs/label"));

    cx.dispatch_keystroke(window, crate::keys::parse_key("enter").unwrap());
    assert_eq!(
        aria_label(cx, window, "setting-row-dev.test.prefs/label-note").as_deref(),
        Some("Saving…")
    );
    cx.run_until_parked();
    assert_eq!(plugin_config(cx, "label"), json!("hi!"));
    assert!(!present(cx, window, "setting-revert-dev.test.prefs/label"));

    click(cx, window, &field);
    cx.simulate_input(window, "?");
    cx.run_until_parked();
    click(cx, window, "setting-revert-dev.test.prefs/label");
    assert_eq!(value_of(cx, window, &field), Some("hi!".into()));
    assert_eq!(plugin_config(cx, "label"), json!("hi!"));
}

#[gpui::test]
fn a_newer_draft_survives_the_reply(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_plugins);
    cx.run_until_parked();
    open_plugin_section(cx, window, PREFS);
    let field = format!("plugin-text-{PREFS}/label");
    click(cx, window, &field);
    cx.simulate_input(window, "!");
    cx.run_until_parked();
    cx.dispatch_keystroke(window, crate::keys::parse_key("enter").unwrap());
    cx.dispatch_keystroke(window, crate::keys::parse_key("x").unwrap());
    cx.simulate_keystrokes(window, "tab");
    cx.run_until_parked();
    assert_eq!(value_of(cx, window, &field), Some("hi!x".into()));
    assert_eq!(plugin_config(cx, "label"), json!("hi!"));
    assert_eq!(focused_of(cx, window, &field), Some(false));
}

#[gpui::test]
fn a_failed_text_save_keeps_the_draft_until_revert(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_plugins);
    cx.run_until_parked();
    open_plugin_section(cx, window, PREFS);
    let field = format!("plugin-text-{PREFS}/label");
    click(cx, window, &field);
    cx.simulate_input(window, "!");
    cx.run_until_parked();
    cx.dispatch_keystroke(window, crate::keys::parse_key("enter").unwrap());
    cx.update(|cx| {
        kg_plugins::PluginHost::global(cx).update(cx, |host, cx| {
            host.disable_loaded(&PluginId(PREFS.into()), cx);
        });
    });
    cx.run_until_parked();
    run_op(
        cx,
        Op::Plugin(PluginOp::Reload {
            id: PluginId(PREFS.into()),
            thread_id: None,
        }),
    );
    assert_eq!(value_of(cx, window, &field), Some("hi!".into()));
    assert_eq!(plugin_config(cx, "label"), json!("hi"));
    assert_eq!(
        aria_label(cx, window, "setting-row-dev.test.prefs/label-note").as_deref(),
        Some("Enter saves.")
    );
    click(cx, window, "setting-revert-dev.test.prefs/label");
    assert_eq!(value_of(cx, window, &field), Some("hi".into()));
}

#[gpui::test]
fn a_failed_switch_keeps_the_saved_value_and_shows_the_error(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_plugins);
    cx.run_until_parked();
    open_plugin_section(cx, window, PREFS);
    cx.update_window(window, |_, window, cx| {
        crate::ui_dispatch::click(
            window,
            &ElementId::Name(format!("plugin-{PREFS}/sounds").into()),
            cx,
        )
        .unwrap();
        kg_plugins::PluginHost::global(cx).update(cx, |host, cx| {
            host.disable_loaded(&PluginId(PREFS.into()), cx);
        });
    })
    .unwrap();
    cx.run_until_parked();
    run_op(
        cx,
        Op::Plugin(PluginOp::Reload {
            id: PluginId(PREFS.into()),
            thread_id: None,
        }),
    );
    assert_eq!(
        value_of(cx, window, &format!("plugin-{PREFS}/sounds")).as_deref(),
        Some("on")
    );
    assert!(
        !present(cx, window, "setting-row-dev.test.prefs/sounds-note"),
        "a disabled plugin's failed toggle does not stay after it returns"
    );
    click(cx, window, &format!("plugin-{PREFS}/sounds"));
    assert_eq!(plugin_config(cx, "sounds"), json!(false));
    assert!(!present(
        cx,
        window,
        "setting-row-dev.test.prefs/sounds-note"
    ));
}

fn saved_preference(cx: &mut TestAppContext, key: &str) -> serde_json::Value {
    match try_op(
        cx,
        Op::Preference(kg_domain::PreferenceOp::Get { key: key.into() }),
    ) {
        Ok(OpResult::Setting(value)) => value,
        other => panic!("preference {key} read as {other:?}"),
    }
}

#[gpui::test]
fn the_archive_age_limit_is_off_until_the_person_turns_it_on(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-general");
    assert_eq!(
        value_of(cx, window, "delete-archived"),
        Some("off".into()),
        "the age limit is off until it is turned on"
    );
    assert_eq!(
        saved_preference(cx, "delete-archived-days"),
        serde_json::Value::Null
    );

    click(cx, window, "delete-archived");
    cx.run_until_parked();
    assert_eq!(saved_preference(cx, "delete-archived"), json!(true));
    assert_eq!(value_of(cx, window, "delete-archived"), Some("on".into()));

    click(cx, window, "delete-archived-days");
    cx.simulate_keystrokes(window, "secondary-a");
    cx.simulate_input(window, "14");
    cx.simulate_keystrokes(window, "enter");
    cx.run_until_parked();
    assert_eq!(saved_preference(cx, "delete-archived-days"), json!(14));

    click(cx, window, "delete-archived-days");
    cx.simulate_keystrokes(window, "secondary-a");
    cx.simulate_input(window, "0");
    cx.simulate_keystrokes(window, "enter");
    cx.run_until_parked();
    assert_eq!(
        saved_preference(cx, "delete-archived-days"),
        json!(14),
        "a limit under one day is not saved"
    );
    let note = aria_label(cx, window, "setting-row-archived-cleanup-note").unwrap_or_default();
    assert!(
        note.contains("Not saved"),
        "a value out of range must not read as saved: {note}"
    );
    assert!(
        note.contains("1 to 3650"),
        "the note names the range: {note}"
    );

    click(cx, window, "delete-archived-days");
    cx.simulate_keystrokes(window, "secondary-a");
    cx.simulate_input(window, "5000");
    cx.simulate_keystrokes(window, "enter");
    cx.run_until_parked();
    assert_eq!(
        saved_preference(cx, "delete-archived-days"),
        json!(14),
        "a limit above ten years is not saved"
    );

    // A number too large for the field is still a whole number: the note names the range.
    click(cx, window, "delete-archived-days");
    cx.simulate_keystrokes(window, "secondary-a");
    cx.simulate_input(window, "99999999999999999999");
    cx.simulate_keystrokes(window, "enter");
    cx.run_until_parked();
    let note = aria_label(cx, window, "setting-row-archived-cleanup-note").unwrap_or_default();
    assert!(
        !note.contains("whole number"),
        "a number past the field's range is a whole number: {note}"
    );
    assert!(
        note.contains("1 to 3650"),
        "the note names the range: {note}"
    );
}

#[gpui::test]
fn a_bad_branch_prefix_says_so_while_typing(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-general");
    click(cx, window, "branch-prefix");
    cx.simulate_input(window, "bad prefix");
    cx.run_until_parked();
    let note = aria_label(cx, window, "setting-row-branch-prefix-note").unwrap_or_default();
    assert!(note.starts_with("Not a valid branch start."), "{note:?}");
}

#[gpui::test]
fn clearing_the_archive_age_says_it_is_not_saved(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-general");
    let field = "delete-archived-days";
    click(cx, window, field);
    cx.simulate_keystrokes(window, "secondary-a");
    cx.simulate_keystrokes(window, "backspace");
    cx.run_until_parked();
    assert_eq!(value_of(cx, window, field), Some(String::new()));
    let note = aria_label(cx, window, "setting-row-archived-cleanup-note").unwrap_or_default();
    assert!(note.starts_with("Not saved."), "{note:?}");
    assert!(note.contains("1 to 3650"), "{note:?}");
}

#[gpui::test]
fn a_workspace_change_keeps_a_focused_text_edit_and_syncs_when_blurred(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-general");
    click(cx, window, "branch-prefix");
    cx.simulate_input(window, "draft");
    cx.run_until_parked();
    assert_eq!(value_of(cx, window, "branch-prefix"), Some("draft".into()));
    for _ in 0..3 {
        cx.update(|cx| {
            Workspace::global(cx).update(cx, |_, cx| {
                cx.emit(kg_core::WorkspaceEvent::Changed);
            });
        });
        cx.run_until_parked();
    }
    assert_eq!(
        value_of(cx, window, "branch-prefix"),
        Some("draft".into()),
        "a workspace change clobbered the focused edit"
    );
    click(cx, window, "settings-search");
    set_preference(cx, "branch-prefix", json!("fix-"));
    cx.update(|cx| {
        Workspace::global(cx).update(cx, |_, cx| {
            cx.emit(kg_core::WorkspaceEvent::Changed);
        });
    });
    wait_until(cx, |cx| {
        value_of(cx, window, "branch-prefix") == Some("fix-".into())
    });
}

#[gpui::test]
fn the_branch_prefix_saves_on_enter_and_a_bad_one_is_not_saved(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-general");
    click(cx, window, "branch-prefix");
    cx.simulate_input(window, "feat/");
    cx.simulate_keystrokes(window, "enter");
    cx.run_until_parked();
    assert_eq!(saved_preference(cx, "branch-prefix"), json!("feat/"));

    click(cx, window, "branch-prefix");
    cx.simulate_input(window, " x");
    cx.simulate_keystrokes(window, "enter");
    cx.run_until_parked();
    assert_eq!(saved_preference(cx, "branch-prefix"), json!("feat/"));
    assert_eq!(
        aria_label(cx, window, "setting-row-branch-prefix-note").as_deref(),
        Some("Not a valid branch start. It must end in / or -, such as feat/ or fix-.")
    );
}

#[gpui::test]
fn a_switch_reports_the_keyboard_and_toggles_from_it(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-general");
    tab_to(cx, window, "agent-integration");
    assert_eq!(
        focused_of(cx, window, "agent-integration"),
        Some(true),
        "the tree did not report the switch the keyboard landed on"
    );
    // Space toggles it, and the tree says so.
    cx.simulate_keystrokes(window, "space");
    cx.run_until_parked();
    assert_eq!(saved(cx, "agent-integration"), json!(false));
}

#[gpui::test]
fn the_notifications_choice_is_one_segmented_control(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-general");
    assert_eq!(role_of(cx, window, "notify"), Some(gpui::Role::RadioGroup));
    assert_eq!(
        role_of(cx, window, "notify-off"),
        Some(gpui::Role::RadioButton)
    );
    assert_eq!(selected_of(cx, window, "notify-all"), Some(true));
    click(cx, window, "notify-off");
    assert_eq!(saved(cx, "notify"), json!("off"));
}

struct StaticPhoneHost(crate::PhoneHostStatus);

impl crate::PhoneHostControl for StaticPhoneHost {
    fn status(&self) -> crate::PhoneHostStatus {
        self.0.clone()
    }

    fn set_enabled(&self, _enabled: bool) -> crate::PhoneHostStatus {
        self.0.clone()
    }

    fn refresh_pairing(&self) -> crate::PhoneHostStatus {
        self.0.clone()
    }

    fn confirm_pairing(&self) -> crate::PhoneHostStatus {
        self.0.clone()
    }
}

struct MutablePhoneHost(std::sync::Arc<std::sync::Mutex<crate::PhoneHostStatus>>);

impl crate::PhoneHostControl for MutablePhoneHost {
    fn status(&self) -> crate::PhoneHostStatus {
        self.0.lock().unwrap().clone()
    }

    fn set_enabled(&self, _enabled: bool) -> crate::PhoneHostStatus {
        self.status()
    }

    fn refresh_pairing(&self) -> crate::PhoneHostStatus {
        self.status()
    }

    fn confirm_pairing(&self) -> crate::PhoneHostStatus {
        self.status()
    }
}

fn phone_status(
    pending_device_id: Option<&str>,
    pending_fingerprint: Option<&str>,
) -> crate::PhoneHostStatus {
    crate::PhoneHostStatus {
        enabled: true,
        endpoint: Some("192.0.2.10:8766".into()),
        pairing_uri: Some("kagan://pair?h=host&t=00&e=192.0.2.10:8766".into()),
        pairing_code: Some("123456".into()),
        pending_device_id: pending_device_id.map(str::to_owned),
        pending_fingerprint: pending_fingerprint.map(str::to_owned),
        error: None,
    }
}

#[gpui::test]
fn phone_approve_is_disabled_until_a_device_redeems_the_link(cx: &mut TestAppContext) {
    use crate::tests::kagan::{disabled, open_then};
    use std::sync::Arc;

    let status = phone_status(None, None);
    let (_, window, _data) = open_then(cx, move |cx| {
        crate::install_phone_host(cx, Arc::new(StaticPhoneHost(status)));
    });
    open_settings(cx, window);
    click(cx, window, "settings-section-general");
    assert_eq!(
        aria_label(cx, window, "setting-row-pair-phone-link-note").as_deref(),
        Some("Code 123456 · Waiting for a device to redeem this link.")
    );
    assert_eq!(disabled(cx, window, "pair-phone-confirm"), Some(true));
}

#[gpui::test]
fn phone_settings_refresh_when_a_device_redeems_the_link(cx: &mut TestAppContext) {
    use crate::tests::kagan::{disabled, open_then};
    use std::sync::{Arc, Mutex};

    let status = Arc::new(Mutex::new(phone_status(None, None)));
    let host = Arc::clone(&status);
    let (_, window, _data) = open_then(cx, move |cx| {
        crate::install_phone_host(cx, Arc::new(MutablePhoneHost(host)));
    });
    open_settings(cx, window);
    click(cx, window, "settings-section-general");
    assert_eq!(disabled(cx, window, "pair-phone-confirm"), Some(true));
    *status.lock().unwrap() = phone_status(Some("kgd1_redeemer"), Some("00112233aabbccdd"));
    wait_until(cx, |cx| {
        disabled(cx, window, "pair-phone-confirm") == Some(false)
    });
    assert_eq!(
        aria_label(cx, window, "setting-row-pair-phone-link-note").as_deref(),
        Some(
            "Code 123456 · Device 00112233aabbccdd (kgd1_redeemer) redeemed this link. Approve only if it matches your device."
        )
    );
}

#[gpui::test]
fn phone_approve_shows_the_redeeming_device(cx: &mut TestAppContext) {
    use crate::tests::kagan::{disabled, open_then};
    use std::sync::Arc;

    let status = phone_status(Some("kgd1_redeemer"), Some("00112233aabbccdd"));
    let (_, window, _data) = open_then(cx, move |cx| {
        crate::install_phone_host(cx, Arc::new(StaticPhoneHost(status)));
    });
    open_settings(cx, window);
    click(cx, window, "settings-section-general");
    assert_eq!(
        aria_label(cx, window, "setting-row-pair-phone-link-note").as_deref(),
        Some(
            "Code 123456 · Device 00112233aabbccdd (kgd1_redeemer) redeemed this link. Approve only if it matches your device."
        )
    );
    assert_eq!(disabled(cx, window, "pair-phone-confirm"), Some(false));
}
