use std::sync::Arc;

use gpui::{AnyWindowHandle, AppContext as _, Entity, TestAppContext};
use kg_core::Workspace;
use kg_domain::{Op, OpResult, PreferenceOp};
use serde_json::Value;

use crate::kagan::Kagan;
use crate::kagan::screen_read;
use crate::remote::{
    RemoteControl, RemoteDevice, RemoteHostEntry, RemoteStatus, install_remote_control,
};
use crate::tests::kagan::{
    add_project, bounds_of, click, label, open, open_empty, open_settings, open_with_plugins_then,
    run_shell, selected_of, setup_with, shell, shows, value_of, wait_until,
};
use crate::tests::settings::page::{aria_label, install_plugins};

const KEY: &str = "setup-guide";

fn stored(cx: &mut TestAppContext) -> Value {
    let read = cx.update(|cx| {
        Workspace::dispatch(Op::Preference(PreferenceOp::Get { key: KEY.into() }), cx)
    });
    let OpResult::Setting(value) = cx.foreground_executor().block_test(read).unwrap() else {
        panic!("a preference value")
    };
    value
}

fn replay(cx: &mut TestAppContext, kagan: &Entity<Kagan>, window: AnyWindowHandle) {
    let _ = kagan;
    open_settings(cx, window);
    click(cx, window, "setup-guide-show");
    cx.run_until_parked();
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
}

#[gpui::test]
fn a_fresh_window_shows_the_guide_and_stores_that_it_is_shown(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_empty(cx);
    assert!(shows(cx, window, "setup-guide"));
    assert!(shows(cx, window, "setup-guide-step-2"));
    assert!(shows(cx, window, "setup-guide-step-3"));
    assert!(shows(cx, window, "setup-guide-step-5"));
    assert_eq!(stored(cx), Value::Bool(true));
}

// The guide shows an unfinished step and keeps the top buttons away until it is hidden.
#[gpui::test]
fn the_guide_offers_a_step_and_the_welcome_buttons_wait(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_empty(cx);
    (1..=5)
        .find(|step| shows(cx, window, &format!("setup-guide-step-{step}")))
        .expect("an unfinished step");
    assert!(!shows(cx, window, "new-personal-thread"));
    assert!(!shows(cx, window, "welcome-add-project"));

    click(cx, window, "setup-guide-dismiss");
    cx.run_until_parked();
    assert!(!shows(cx, window, "setup-guide"));
    assert!(shows(cx, window, "new-personal-thread"));
    assert!(shows(cx, window, "welcome-add-project"));
}

// A data folder from before the guide existed: a standard project already holds work.
fn open_upgrader(cx: &mut TestAppContext) -> (Entity<Kagan>, AnyWindowHandle, tempfile::TempDir) {
    let data = setup_with(cx, false);
    let folder = data.path().join("work");
    std::fs::create_dir_all(&folder).unwrap();
    add_project(cx, &folder);
    let task = cx.update(crate::kagan::open);
    let kagan = cx.foreground_executor().block_test(task).unwrap();
    cx.run_until_parked();
    let window = cx.update(|cx| cx.windows()[0]);
    (kagan, window, data)
}

#[gpui::test]
fn an_upgrader_with_a_project_never_sees_the_guide(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_upgrader(cx);
    assert!(!shows(cx, window, "setup-guide"));
    assert_eq!(stored(cx), Value::Bool(false));
}

#[gpui::test]
fn hide_stores_the_choice_and_the_guide_stays_hidden(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_empty(cx);
    click(cx, window, "setup-guide-dismiss");
    cx.run_until_parked();
    assert!(!shows(cx, window, "setup-guide"));
    assert_eq!(stored(cx), Value::Bool(false));
}

#[gpui::test]
fn replay_brings_the_guide_back_after_hide(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open_empty(cx);
    click(cx, window, "setup-guide-dismiss");
    cx.run_until_parked();
    replay(cx, &kagan, window);
    assert!(shows(cx, window, "setup-guide"));
}

#[gpui::test]
fn adding_a_project_marks_step_two_done(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open_empty(cx);
    let folder = data.path().join("project");
    std::fs::create_dir_all(&folder).unwrap();
    add_project(cx, &folder);
    wait_until(cx, |cx| shows(cx, window, "setup-guide-done-2"));
    assert!(!shows(cx, window, "setup-guide-step-2"));
}

#[gpui::test]
fn starting_a_thread_marks_step_three_done(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open_empty(cx);
    let folder = data.path().join("project");
    std::fs::create_dir_all(&folder).unwrap();
    let project = add_project(cx, &folder);
    let run = kg_domain::Run {
        link: kg_domain::Link::Terminal,
        project_id: project.id,
        program: shell().into(),
        title: None,
        environment: kg_domain::EnvironmentSpec::ProjectDefault,
        visibility: None,
        parent_thread_id: None,
        quiet: false,
        lifecycle_owner_thread_id: None,
        options: Vec::new(),
        prompt: None,
        prompt_file: None,
        metadata: None,
    };
    let started = cx
        .update(|cx| Workspace::dispatch(Op::Thread(kg_domain::ThreadOp::Run(Box::new(run))), cx));
    cx.foreground_executor().block_test(started).unwrap();
    wait_until(cx, |cx| shows(cx, window, "setup-guide-done-3"));
}

#[gpui::test]
fn an_installed_plugin_marks_step_four_done(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open_with_plugins_then(cx, install_plugins);
    cx.run_until_parked();
    replay(cx, &kagan, window);
    assert!(shows(cx, window, "setup-guide-done-4"));
}

#[gpui::test]
fn general_settings_has_the_command_line_row(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        crate::ui_dispatch::scroll_within(
            window,
            &gpui::ElementId::Name("settings-page".into()),
            None,
            gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(-3000.))),
            cx,
        )
        .unwrap();
    })
    .unwrap();
    cx.run_until_parked();
    assert!(shows(cx, window, "setting-row-kg-command"));
}

#[gpui::test]
fn hiding_the_guide_says_where_to_bring_it_back(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_empty(cx);
    click(cx, window, "setup-guide-dismiss");
    wait_until(cx, |cx| {
        value_of(cx, window, "toast-message")
            .is_some_and(|message| message.contains("Settings, under General"))
    });
}

// The guide's last step and the Installed page name one list of what a plugin adds.
#[gpui::test]
fn the_guide_and_installed_name_the_same_plugin_additions(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_empty(cx);
    let guide = aria_label(cx, window, "setup-guide-step-4-note").unwrap_or_default();
    open_settings(cx, window);
    click(cx, window, "settings-section-installed");
    cx.run_until_parked();
    let page = label(cx, window, "installed-empty-line");
    assert_eq!(page, "Plugins add panels, pages, commands and tools.");
    assert!(
        guide.starts_with(&page),
        "the guide says {guide:?}, the page {page:?}"
    );
}

// The guide is drawn on the empty window, so asking for it with a thread open says where it is
// instead of leaving the row looking dead.
#[gpui::test]
fn showing_the_guide_with_a_thread_open_says_it_shows_on_the_empty_window(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    assert_eq!(cx.update(|cx| kagan.read(cx).shown_thread(cx)), Some(id));
    open_settings(cx, window);
    cx.run_until_parked();
    click(cx, window, "setup-guide-show");
    cx.run_until_parked();
    assert!(!shows(cx, window, "setup-guide"));
    wait_until(cx, |cx| {
        value_of(cx, window, "toast-message")
            .is_some_and(|message| message.contains("empty window"))
    });
    assert_eq!(stored(cx), Value::Bool(true));
}

#[gpui::test]
fn install_hint_aligns_flush_left_with_step_description(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open_empty(cx);
    kagan.update(cx, |kagan, cx| {
        kagan.set_agent_ready_for_test(Some(false), cx);
    });
    cx.run_until_parked();
    assert!(shows(cx, window, "setup-guide-install-hint"));
    let note = bounds_of(cx, window, "setup-guide-step-1-note");
    let link = bounds_of(cx, window, "setup-guide-install-hint-label");
    assert!(
        (f32::from(link.left()) - f32::from(note.left())).abs() <= 1.0,
        "install hint left ({:?}) should align flush with step note left ({:?})",
        link.left(),
        note.left(),
    );
}

#[gpui::test]
fn remote_step_opens_remote_settings(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_empty(cx);
    assert!(shows(cx, window, "setup-guide-step-5"));
    click(cx, window, "setup-guide-step-5");
    cx.run_until_parked();
    assert_eq!(
        selected_of(cx, window, "settings-section-remote"),
        Some(true)
    );
}

struct StubRemote(RemoteStatus);

impl RemoteControl for StubRemote {
    fn status(&self) -> RemoteStatus {
        self.0.clone()
    }

    fn set_enabled(&self, _: bool) -> RemoteStatus {
        self.0.clone()
    }

    fn refresh_pairing(&self) -> RemoteStatus {
        self.0.clone()
    }

    fn confirm_pairing(&self) -> RemoteStatus {
        self.0.clone()
    }

    fn revoke_device(&self, _: &str) -> RemoteStatus {
        self.0.clone()
    }

    fn pair_remote(&self, _: &str, _: &str) -> RemoteStatus {
        self.0.clone()
    }

    fn remove_remote(&self, _: &str) -> RemoteStatus {
        self.0.clone()
    }

    fn connect_remote(&self, _: &str) -> Result<(), String> {
        Ok(())
    }
}

fn check_remote_completes_step_five(cx: &mut TestAppContext, status: RemoteStatus) {
    let (_kagan, window, _data) = open_empty(cx);
    assert!(shows(cx, window, "setup-guide-step-5"));
    cx.update(|cx| {
        install_remote_control(cx, Arc::new(StubRemote(status)));
        cx.refresh_windows();
    });
    cx.run_until_parked();
    assert!(shows(cx, window, "setup-guide-done-5"));
    assert!(!shows(cx, window, "setup-guide-step-5"));
}

#[gpui::test]
fn enabled_remote_host_marks_step_five_done(cx: &mut TestAppContext) {
    check_remote_completes_step_five(
        cx,
        RemoteStatus {
            enabled: true,
            ..RemoteStatus::default()
        },
    );
}

#[gpui::test]
fn disabled_remote_with_a_paired_device_marks_step_five_done(cx: &mut TestAppContext) {
    check_remote_completes_step_five(
        cx,
        RemoteStatus {
            enabled: false,
            devices: vec![RemoteDevice {
                id: "kgd1_device".into(),
                label: "iPhone".into(),
                scope: "owner".into(),
                fingerprint: "1234567890abcdef".into(),
            }],
            ..RemoteStatus::default()
        },
    );
}

#[gpui::test]
fn disabled_remote_with_a_saved_host_marks_step_five_done(cx: &mut TestAppContext) {
    check_remote_completes_step_five(
        cx,
        RemoteStatus {
            enabled: false,
            remote_hosts: vec![RemoteHostEntry {
                alias: "Build box".into(),
                host_id: "kg1_host".into(),
                endpoint: "192.0.2.10:8766".into(),
            }],
            ..RemoteStatus::default()
        },
    );
}

#[gpui::test]
fn start_thread_step_opens_the_standard_project(cx: &mut TestAppContext) {
    let (kagan, window, data) = open_empty(cx);
    let folder = data.path().join("project");
    std::fs::create_dir_all(&folder).unwrap();
    let project = add_project(cx, &folder);
    wait_until(cx, |cx| shows(cx, window, "setup-guide-step-3"));
    click(cx, window, "setup-guide-step-3");
    assert!(shows(cx, window, "start-title"));
    assert_eq!(
        cx.update(|cx| screen_read::start_project(kagan.read(cx))),
        Some(project.id)
    );
}

#[gpui::test]
fn plugins_step_opens_plugin_settings(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_empty(cx);
    wait_until(cx, |cx| shows(cx, window, "setup-guide-step-4"));
    click(cx, window, "setup-guide-step-4");
    assert_eq!(
        selected_of(cx, window, "settings-section-installed"),
        Some(true)
    );
}
