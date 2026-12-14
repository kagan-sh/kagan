use std::path::{Path, PathBuf};

use gpui_kit::component::WindowExt as _;
use gpui_kit::{AnyWindowHandle, AppContext as _, ElementId, Modifiers, TestAppContext};
use kg_core::{Target, Updater, Workspace};
use kg_domain::{Op, OpError, OpResult, UI_PERSON_ONLY, UiOp, UpdateState};
use serde_json::json;

use crate::tests::kagan::{
    click, label, open, open_settings, present, press, release, shows, value_of, wait_until,
};

fn bundle(dir: &Path) -> PathBuf {
    let exe = dir.join("Applications/kagan.app/Contents/MacOS/kg");
    std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
    exe
}

fn offer(cx: &mut TestAppContext, target: Target) {
    cx.update(|cx| {
        Updater::global(cx).update(cx, |updater, cx| {
            updater.use_state(
                UpdateState::Available {
                    version: "99.0.0".into(),
                    notes: "https://github.com/kagan-sh/kagan/releases/tag/v99.0.0".into(),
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

fn notice(cx: &mut TestAppContext, window: AnyWindowHandle) -> Vec<&'static str> {
    open_menu(cx, window);
    let items = [
        "update-notes",
        "update-later",
        "update-install",
        "update-copy",
        "update-hide",
    ]
    .into_iter()
    .filter(|name| shows(cx, window, name))
    .collect();
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
    items
}

fn open_menu(cx: &mut TestAppContext, window: AnyWindowHandle) {
    click(cx, window, "activity-update");
    cx.run_until_parked();
}

#[gpui_kit::test]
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
    assert_eq!(notice(cx, window), ["update-notes", "update-hide"]);

    open_menu(cx, window);
    click(cx, window, "update-hide");
    assert!(!shows(cx, window, "activity-update"));
}

#[gpui_kit::test]
fn kg_ui_cannot_install_an_update(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    offer(
        cx,
        Target::find("macos", &bundle(data.path()), None, None, &[]),
    );
    for name in ["update-install", "update-later"] {
        open_menu(cx, window);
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
    }
    assert!(shows(cx, window, "activity-update"));
}

#[gpui_kit::test]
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

#[gpui_kit::test]
fn kg_ui_cannot_confirm_an_install_a_person_asked_for(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    offer(
        cx,
        Target::find("macos", &bundle(data.path()), None, None, &[]),
    );
    open_menu(cx, window);
    let at = cx
        .update_window(window, |_, window, _| {
            crate::ui_registry::find(window, &ElementId::Name("update-install".into()))
                .map(|element| element.bounds.center())
        })
        .unwrap()
        .unwrap();
    press(cx, window, at, 1, Modifiers::none());
    release(cx, window, at, 1, Modifiers::none());
    cx.run_until_parked();
    let asked = cx
        .update_window(window, |_, window, cx| window.has_active_dialog(cx))
        .unwrap();
    assert!(asked, "a person's click opens the question");

    let op = Op::Ui(UiOp::Key {
        keystroke: "enter".into(),
        window: 0,
    });
    let task = cx.update(|cx| Workspace::dispatch(op, cx));
    let keyed = cx.foreground_executor().block_test(task);
    cx.run_until_parked();
    assert!(
        matches!(keyed, Err(OpError::Invalid(ref message)) if message == UI_PERSON_ONLY),
        "{keyed:?}"
    );
    assert!(matches!(
        cx.update(|cx| Updater::global(cx).read(cx).state().clone()),
        UpdateState::Available { .. }
    ));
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

#[gpui_kit::test]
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
    crate::tests::kagan::press_key(cx, window, "escape");
    cx.run_until_parked();
    let strip = rect(cx, window, "activity-strip");
    let button = rect(cx, window, "activity-update");
    assert!(
        button.0 >= strip.0 && button.1 >= strip.1 && button.1 + button.3 <= strip.1 + strip.3,
        "the update line sits inside the list's foot"
    );
}

#[gpui_kit::test]
fn a_ready_install_keeps_the_menu_so_restart_can_still_be_chosen(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let target = Target::find("macos", &bundle(data.path()), None, None, &[]);
    cx.update(|cx| {
        Updater::global(cx).update(cx, |updater, cx| {
            updater.use_state(
                UpdateState::Ready {
                    version: "99.0.0".into(),
                    notes: "https://github.com/kagan-sh/kagan/releases/tag/v99.0.0".into(),
                    at_quit: true,
                },
                target,
                cx,
            );
        });
    });
    cx.run_until_parked();
    assert_eq!(
        notice(cx, window),
        ["update-notes", "update-install"],
        "a ready install still offers its notes and its restart"
    );
}

#[gpui_kit::test]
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
