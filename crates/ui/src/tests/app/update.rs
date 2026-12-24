use std::path::{Path, PathBuf};

use crate::updater::Updater;
use gpui::{AnyWindowHandle, AppContext as _, ElementId, TestAppContext};
use kg_core::{Target, Workspace};
use kg_domain::{Op, OpError, OpResult, UI_PERSON_ONLY, UiOp, UpdateState};
use kg_kit::component::WindowExt as _;
use serde_json::json;

use crate::tests::kagan::{
    click, label, open, open_settings, present, press_key, run_shell, shows, value_of, wait_until,
};

const NOTES: &str = "### New\n\n- A faster update.";

fn bundle(dir: &Path) -> PathBuf {
    let exe = dir.join("Applications/kagan.app/Contents/MacOS/kg");
    std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
    exe
}

fn offer(cx: &mut TestAppContext, target: Target) {
    offer_with_notes(cx, target, Some(NOTES));
}

fn offer_with_notes(cx: &mut TestAppContext, target: Target, notes_markdown: Option<&str>) {
    cx.update(|cx| {
        Updater::global(cx).update(cx, |updater, cx| {
            updater.use_state(
                UpdateState::Available {
                    version: "99.0.0".into(),
                    notes: "https://github.com/kagan-sh/kagan/releases/tag/v99.0.0".into(),
                    notes_markdown: notes_markdown.map(str::to_owned),
                },
                target,
                cx,
            );
        });
    });
    cx.run_until_parked();
}

fn ui_click(cx: &mut TestAppContext, name: &str) -> Result<OpResult, OpError> {
    let op = Op::Ui(UiOp::Click {
        element_id: name.into(),
        within: None,
        window: 0,
    });
    let task = cx.update(|cx| Workspace::dispatch(op, cx));
    cx.foreground_executor().block_test(task)
}

fn dialog_open(cx: &mut TestAppContext, window: AnyWindowHandle) -> bool {
    cx.update_window(window, |_, window, cx| window.has_active_dialog(cx))
        .unwrap()
}

fn open_update(cx: &mut TestAppContext, window: AnyWindowHandle) {
    click(cx, window, "activity-update");
    wait_until(cx, |cx| shows(cx, window, "update-modal"));
}

fn close_with_escape(cx: &mut TestAppContext, window: AnyWindowHandle) {
    press_key(cx, window, "escape");
    wait_until(cx, |cx| !dialog_open(cx, window));
}

fn notice(cx: &mut TestAppContext, window: AnyWindowHandle) -> Vec<&'static str> {
    open_update(cx, window);
    let items = [
        "update-notes",
        "update-later",
        "update-install",
        "update-copy",
        "update-notes-primary",
        "update-hide",
    ]
    .into_iter()
    .filter(|name| shows(cx, window, name))
    .collect();
    close_with_escape(cx, window);
    items
}

#[gpui::test]
fn each_install_kind_offers_its_own_way_to_update(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let exe = bundle(data.path());
    let brew = data.path().join("brew");
    std::fs::create_dir_all(brew.join("Caskroom/kagan")).unwrap();
    let image = data.path().join("kagan.AppImage");

    offer(cx, Target::find("macos", &exe, None, None, &[]));
    assert!(shows(cx, window, "activity-update"));
    assert_eq!(
        notice(cx, window),
        [
            "update-notes",
            "update-later",
            "update-install",
            "update-hide"
        ]
    );

    offer(
        cx,
        Target::find(
            "linux",
            Path::new("/opt/.mount_kagan/kg"),
            Some(image),
            Some(Path::new("/opt/.mount_kagan")),
            &[],
        ),
    );
    assert!(notice(cx, window).contains(&"update-install"));

    offer(cx, Target::find("macos", &exe, None, None, &[brew]));
    assert_eq!(
        notice(cx, window),
        ["update-notes", "update-copy", "update-hide"]
    );

    offer(
        cx,
        Target::find("linux", Path::new("/usr/bin/kg"), None, None, &[]),
    );
    assert_eq!(
        notice(cx, window),
        ["update-notes", "update-notes-primary", "update-hide"]
    );

    open_update(cx, window);
    click(cx, window, "update-hide");
    wait_until(cx, |cx| !dialog_open(cx, window));
    assert!(!shows(cx, window, "activity-update"));
}

#[gpui::test]
fn the_update_card_shows_signed_notes_and_the_running_warning(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let _thread = run_shell(cx);
    offer(
        cx,
        Target::find("macos", &bundle(data.path()), None, None, &[]),
    );
    open_update(cx, window);
    assert_eq!(
        label(cx, window, "update-title"),
        "kagan 99.0.0 is available"
    );
    assert_eq!(
        value_of(cx, window, "update-status").as_deref(),
        Some("Update available")
    );
    let subtitle = value_of(cx, window, "update-subtitle").unwrap_or_default();
    assert!(subtitle.contains("Signed release notes"), "{subtitle}");
    assert_eq!(value_of(cx, window, "update-body").as_deref(), Some(NOTES));
    let warning = value_of(cx, window, "update-warning").unwrap_or_default();
    assert!(
        warning.contains("running program"),
        "warning should name the running program: {warning}"
    );
    assert!(shows(cx, window, "update-notes"));
    assert!(shows(cx, window, "update-install"));
    assert_eq!(label(cx, window, "update-install"), "Restart & install");
    close_with_escape(cx, window);
}

#[gpui::test]
fn the_update_card_falls_back_to_full_notes_when_markdown_is_absent(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    offer_with_notes(
        cx,
        Target::find("macos", &bundle(data.path()), None, None, &[]),
        None,
    );
    open_update(cx, window);
    let body = value_of(cx, window, "update-body").unwrap_or_default();
    assert!(body.contains("full release notes"), "{body}");
    assert!(!shows(cx, window, "update-warning"));
    let subtitle = value_of(cx, window, "update-subtitle").unwrap_or_default();
    assert!(!subtitle.contains("Signed"), "{subtitle}");
    close_with_escape(cx, window);
}

#[gpui::test]
fn kg_ui_cannot_install_an_update(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    offer(
        cx,
        Target::find("macos", &bundle(data.path()), None, None, &[]),
    );
    for name in ["update-install", "update-later"] {
        open_update(cx, window);
        let clicked = ui_click(cx, name);
        assert!(
            matches!(clicked, Err(OpError::Invalid(ref message)) if message == UI_PERSON_ONLY),
            "{name}: {clicked:?}"
        );
        cx.run_until_parked();
        assert!(matches!(
            cx.update(|cx| Updater::global(cx).read(cx).state().clone()),
            UpdateState::Available { .. }
        ));
        close_with_escape(cx, window);
    }
    assert!(shows(cx, window, "activity-update"));
}

#[gpui::test]
fn settings_shows_the_version_and_the_automatic_check_starts_off(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-updates");
    assert!(present(cx, window, "setting-row-update-version"));
    assert_eq!(
        label(cx, window, "setting-row-update-version"),
        format!("Version {}", env!("CARGO_PKG_VERSION"))
    );
    // The row says how this copy was installed, in words a person who did not build kagan knows.
    let line = cx.update(|cx| match Updater::global(cx).read(cx).kind() {
        kg_domain::InstallKind::Homebrew => "Installed with Homebrew.",
        kg_domain::InstallKind::Other => "Built from source.",
        kg_domain::InstallKind::App
        | kg_domain::InstallKind::Installer
        | kg_domain::InstallKind::AppImage => "Installed from the installer.",
    });
    assert_eq!(label(cx, window, "setting-row-update-version-note"), line);
    assert!(present(cx, window, "update-check-now"));
    assert_eq!(value_of(cx, window, "update-check").as_deref(), Some("off"));
    click(cx, window, "update-check");
    wait_until(cx, |cx| {
        let task = cx.update(|cx| {
            Workspace::dispatch(
                Op::Preference(kg_domain::PreferenceOp::Get {
                    key: "update-check".into(),
                }),
                cx,
            )
        });
        matches!(cx.foreground_executor().block_test(task), Ok(OpResult::Setting(value)) if value == json!(true))
    });
    assert_eq!(value_of(cx, window, "update-check").as_deref(), Some("on"));
}

#[gpui::test]
fn settings_updates_opens_the_update_card(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-updates");
    assert!(!shows(cx, window, "update-open"));
    offer(
        cx,
        Target::find("macos", &bundle(data.path()), None, None, &[]),
    );
    wait_until(cx, |cx| shows(cx, window, "update-open"));
    click(cx, window, "update-open");
    wait_until(cx, |cx| shows(cx, window, "update-modal"));
    assert!(shows(cx, window, "update-install"));
    close_with_escape(cx, window);
}

fn rect(cx: &mut TestAppContext, window: AnyWindowHandle, name: &str) -> (f32, f32, f32, f32) {
    cx.update_window(window, |_, window, _| {
        let bounds = crate::ui_registry::find(window, &ElementId::Name(name.into()))
            .expect("an element on screen")
            .bounds;
        (
            bounds.origin.x.as_f32(),
            bounds.origin.y.as_f32(),
            bounds.size.width.as_f32(),
            bounds.size.height.as_f32(),
        )
    })
    .unwrap()
}

#[gpui::test]
fn an_update_does_not_add_a_banner_to_the_page_or_move_it(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    open_settings(cx, window);
    cx.run_until_parked();
    let close = rect(cx, window, "settings-close");
    let title = rect(cx, window, "settings-title");
    offer(
        cx,
        Target::find("macos", &bundle(data.path()), None, None, &[]),
    );
    assert!(
        !shows(cx, window, "update-notice"),
        "the page has no banner; the strip carries the update"
    );
    assert_eq!(rect(cx, window, "settings-close"), close);
    assert_eq!(rect(cx, window, "settings-title"), title);
    press_key(cx, window, "escape");
    cx.run_until_parked();
    let strip = rect(cx, window, "activity-strip");
    let button = rect(cx, window, "activity-update");
    assert!(
        button.0 >= strip.0 && button.1 >= strip.1 && button.1 + button.3 <= strip.1 + strip.3,
        "the update line sits inside the list's foot"
    );
}

#[gpui::test]
fn a_ready_install_keeps_the_menu_so_restart_can_still_be_chosen(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let target = Target::find("macos", &bundle(data.path()), None, None, &[]);
    cx.update(|cx| {
        Updater::global(cx).update(cx, |updater, cx| {
            updater.use_state(
                UpdateState::Ready {
                    version: "99.0.0".into(),
                    notes: "https://github.com/kagan-sh/kagan/releases/tag/v99.0.0".into(),
                    notes_markdown: Some(NOTES.into()),
                    at_quit: true,
                },
                target,
                cx,
            );
        });
    });
    cx.run_until_parked();
    open_update(cx, window);
    assert_eq!(
        label(cx, window, "update-title"),
        "kagan 99.0.0 is ready to install"
    );
    assert_eq!(
        value_of(cx, window, "update-status").as_deref(),
        Some("Update ready")
    );
    assert!(shows(cx, window, "update-notes"));
    assert!(shows(cx, window, "update-install"));
    assert!(!shows(cx, window, "update-later"));
    assert!(shows(cx, window, "update-hide"));
    close_with_escape(cx, window);
}

#[gpui::test]
fn a_ready_install_not_yet_set_for_quit_still_offers_at_quit(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let target = Target::find("macos", &bundle(data.path()), None, None, &[]);
    cx.update(|cx| {
        Updater::global(cx).update(cx, |updater, cx| {
            updater.use_state(
                UpdateState::Ready {
                    version: "99.0.0".into(),
                    notes: "https://github.com/kagan-sh/kagan/releases/tag/v99.0.0".into(),
                    notes_markdown: None,
                    at_quit: false,
                },
                target,
                cx,
            );
        });
    });
    cx.run_until_parked();
    assert_eq!(
        notice(cx, window),
        [
            "update-notes",
            "update-later",
            "update-install",
            "update-hide"
        ]
    );
}

#[gpui::test]
fn the_update_row_sits_below_rooms_and_spans_full_width(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    offer(
        cx,
        Target::find("macos", &bundle(data.path()), None, None, &[]),
    );
    let plugins = rect(cx, window, "plugins-door");
    let button = rect(cx, window, "activity-update");
    assert!(
        button.1 >= plugins.1 + plugins.3,
        "update row sits below sidebar rooms, not under Add project"
    );
    assert!(
        (button.2 - plugins.2).abs() < 2.0,
        "update row fills the full sidebar width ({} vs {})",
        button.2,
        plugins.2
    );
    assert_eq!(
        crate::tests::kagan::label(cx, window, "activity-update"),
        "Update to v99.0.0"
    );
}

#[gpui::test]
fn a_fresh_install_does_not_open_whats_new(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.run_until_parked();
    assert!(!shows(cx, window, "whats-new-modal"));
    assert!(!dialog_open(cx, window));
}

#[gpui::test]
fn cached_notes_open_whats_new_once_until_dismissed(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.update(|cx| {
        Updater::global(cx).update(cx, |updater, cx| {
            updater.use_whats_new(Some("### New\n\n- Fresh notes.".into()), None, cx);
        });
    });
    wait_until(cx, |cx| shows(cx, window, "whats-new-modal"));
    assert_eq!(
        label(cx, window, "whats-new-title"),
        format!("What's new in {}", env!("CARGO_PKG_VERSION"))
    );
    assert_eq!(
        value_of(cx, window, "whats-new-badge").as_deref(),
        Some("Just installed")
    );
    assert_eq!(
        value_of(cx, window, "whats-new-subtitle").as_deref(),
        Some("Signed release notes")
    );
    assert_eq!(
        value_of(cx, window, "whats-new-body").as_deref(),
        Some("### New\n\n- Fresh notes.")
    );
    assert!(shows(cx, window, "whats-new-notes"));
    click(cx, window, "whats-new-done");
    wait_until(cx, |cx| !shows(cx, window, "whats-new-modal"));
    assert!(!cx.update(|cx| Updater::global(cx).read(cx).whats_new_pending()));
    cx.run_until_parked();
    assert!(!shows(cx, window, "whats-new-modal"));
}

#[gpui::test]
fn empty_or_already_seen_cached_notes_do_not_open_whats_new(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.update(|cx| {
        Updater::global(cx).update(cx, |updater, cx| {
            updater.use_whats_new(Some("   ".into()), None, cx);
        });
    });
    cx.run_until_parked();
    assert!(!shows(cx, window, "whats-new-modal"));
    let current = cx.update(|cx| Updater::global(cx).read(cx).version());
    cx.update(|cx| {
        Updater::global(cx).update(cx, |updater, cx| {
            updater.use_whats_new(Some("### New\n\n- Fresh notes.".into()), Some(current), cx);
        });
    });
    cx.run_until_parked();
    assert!(!shows(cx, window, "whats-new-modal"));
}

#[gpui::test]
fn manual_whats_new_falls_back_to_the_github_release_link(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.dispatch_action(window, crate::kagan::WhatsNew);
    wait_until(cx, |cx| shows(cx, window, "whats-new-modal"));
    let body = value_of(cx, window, "whats-new-body").unwrap_or_default();
    assert!(body.contains("GitHub"), "{body}");
    assert_eq!(
        value_of(cx, window, "whats-new-subtitle").as_deref(),
        Some("Release notes on GitHub")
    );
    assert!(shows(cx, window, "whats-new-notes"));
    click(cx, window, "whats-new-notes");
    assert!(
        cx.opened_url()
            .is_some_and(|url| url.contains("/releases/tag/v"))
    );
    press_key(cx, window, "escape");
    wait_until(cx, |cx| !dialog_open(cx, window));
}
