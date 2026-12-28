#![cfg_attr(
    unix,
    expect(
        clippy::disallowed_types,
        reason = "temporary W0-B allowlist: std::process::Command call sites are cleaned up in W1 and W2"
    )
)]
use std::path::Path;
#[cfg(unix)]
use std::process::Command;
use std::time::Duration;

use gpui::TestAppContext;
use kg_core::Workspace;
use kg_domain::{Op, OpError, OpResult, OutdatedPlugin, Plugin, PluginId, PluginOp, ThreadOp};
use serde_json::json;

use crate::host::Hold;
use crate::manifest::Grant;
use crate::source;

use super::{
    ID, activation_of, answer, answer_standalone, assert_folder_did_not_land, assert_folder_landed,
    call, config_get, config_set, git, git_url, hold_at, install, installed, installing_now,
    loaded, open, open_kept, plugin_dir, plugin_disable, plugin_enable, plugin_op, plugin_record,
    plugin_reload, plugin_remove, plugin_update, queue_folder, records, run, sample_manifest,
    save_notes_now, set_notes, standalone_approval, stored_value, thread, tool_names, unique,
    write_plugin,
};

fn git_plugin_repo(branch: &str) -> tempfile::TempDir {
    let repo = tempfile::tempdir().unwrap();
    let initial = format!("--initial-branch={branch}");
    git(repo.path(), &["init", "--quiet", &initial]);
    write_plugin(&repo.path().join("echo"), &sample_manifest());
    git(repo.path(), &["add", "."]);
    git(repo.path(), &["commit", "--quiet", "-m", "one"]);
    repo
}

fn install_approved(cx: &mut TestAppContext, source: String) {
    let installing = plugin_op(cx, install(source, Some(thread()), Some("echo")));
    answer(cx, "approve");
    cx.foreground_executor().block_test(installing).unwrap();
}

fn newer_manifest(version: &str) -> serde_json::Value {
    let mut manifest = sample_manifest();
    manifest["version"] = json!(version);
    manifest
}

fn commit_plugin(repo: &Path, manifest: &serde_json::Value) {
    write_plugin(&repo.join("echo"), manifest);
    git(repo, &["commit", "--quiet", "-am", "two"]);
}

fn install_git_repo(cx: &mut TestAppContext, repo: &Path, reference: &str) {
    let source = format!("git:{}@{reference}", git_url(repo));
    open(cx, &[]);
    install_approved(cx, source);
}

fn approve_update(cx: &mut TestAppContext) {
    let updating = plugin_op(
        cx,
        plugin_update(
            kg_domain::UpdateTarget::One(PluginId(ID.into())),
            Some(thread()),
        ),
    );
    assert_eq!(
        answer(cx, "approve").title,
        format!("Update Echo to 1.0.0 ({ID})?")
    );
    cx.foreground_executor().block_test(updating).unwrap();
}

#[test]
fn clear_staging_removes_only_the_staging_folders() {
    let dir = tempfile::tempdir().unwrap();
    let left_behind = dir.path().join(".staging-old");
    std::fs::create_dir_all(left_behind.join("inner")).unwrap();
    let plugin = dir.path().join("dev.test.keep");
    std::fs::create_dir_all(&plugin).unwrap();
    source::clear_staging(dir.path());
    assert!(!left_behind.exists());
    assert!(plugin.exists());
}

#[cfg(unix)]
#[test]
fn git_fetch_respects_proxy_and_ssh_settings() {
    use std::os::unix::fs::PermissionsExt as _;

    if let Some(case) = std::env::var_os("KAGAN_FETCH_CASE") {
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("called");
        let source = source::Source::parse(&std::env::var("KAGAN_FETCH_SOURCE").unwrap()).unwrap();
        let (_keep, stop) = async_channel::bounded(1);
        let result = source::fetch(&source, None, dir.path(), dir.path(), &stop);
        if case == "unreachable" {
            assert!(
                matches!(result, Err(OpError::Failed(message)) if message.contains("could not reach 127.0.0.1"))
            );
            assert!(!marker.exists());
        } else {
            assert!(
                matches!(result, Err(OpError::Failed(message)) if message.contains("git failed"))
            );
        }
        return;
    }

    let dir = tempfile::tempdir().unwrap();
    let git = dir.path().join("git");
    let log = dir.path().join("git-log");
    std::fs::write(&git, "#!/bin/sh\nif [ \"$1\" = \"-c\" ] && [ \"$5\" = config ]; then\n  case \"$7\" in http.proxy) printf '%s' \"$KAGAN_TEST_PROXY\";; core.sshCommand) printf '%s' \"$KAGAN_TEST_SSH\";; esac\n  exit 0\nfi\nprintf '%s' \"${GIT_SSH_COMMAND-unset}\" > \"$KAGAN_TEST_LOG\"\necho fake >&2\nexit 1\n").unwrap();
    std::fs::set_permissions(&git, std::fs::Permissions::from_mode(0o755)).unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let https = format!("git:https://127.0.0.1:{port}/repo@main");
    let run = |case: &str, source: &str, vars: &[(&str, &str)], expected: Option<&str>| {
        let _ = std::fs::remove_file(&log);
        let mut child = Command::new(std::env::current_exe().unwrap());
        child
            .args([
                "--exact",
                "tests::install::git_fetch_respects_proxy_and_ssh_settings",
                "--nocapture",
            ])
            .env_clear()
            .env("PATH", dir.path())
            .env("HOME", dir.path())
            .env("KAGAN_FETCH_CASE", case)
            .env("KAGAN_FETCH_SOURCE", source)
            .env("KAGAN_TEST_LOG", &log);
        for (key, value) in vars {
            child.env(key, value);
        }
        let output = child.output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stdout)
        );
        if let Some(expected) = expected {
            assert_eq!(std::fs::read_to_string(&log).unwrap(), expected);
        } else {
            assert!(!log.exists());
        }
    };
    run("unreachable", &https, &[("HTTPS_PROXY", "")], None);
    run("unreachable", &https, &[("KAGAN_TEST_PROXY", "")], None);
    for key in [
        "HTTPS_PROXY",
        "https_proxy",
        "HTTP_PROXY",
        "http_proxy",
        "ALL_PROXY",
        "all_proxy",
    ] {
        run("proxy", &https, &[(key, "proxy")], Some("unset"));
    }
    run(
        "proxy",
        &https,
        &[("KAGAN_TEST_PROXY", "proxy")],
        Some("unset"),
    );
    let ssh = "git:ssh://example.invalid/repo@main";
    run("ssh", ssh, &[], Some("ssh -o ConnectTimeout=15"));
    run("ssh", ssh, &[("GIT_SSH_COMMAND", "custom")], Some("custom"));
    run("ssh", ssh, &[("KAGAN_TEST_SSH", "custom")], Some("unset"));
}

#[gpui::test]
fn an_install_or_removal_whose_command_stopped_never_acts(cx: &mut TestAppContext) {
    let plugin = plugin_dir();
    let source = plugin.path().display().to_string();
    open(cx, &[]);
    let approvals =
        |cx: &mut TestAppContext| cx.read(|cx| Workspace::global(cx).read(cx).approvals().count());
    let install_for = |cx: &mut TestAppContext, gone| {
        let op = Op::Plugin(install(source.clone(), None, None));
        let task =
            cx.update(|cx| Workspace::dispatch_for(op, Some(kg_core::Requester::new(gone)), cx));
        cx.run_until_parked();
        task
    };

    let (present, gone) = async_channel::bounded::<()>(1);
    let stopped = install_for(cx, gone);
    assert_eq!(approvals(cx), 1);
    drop(present);
    cx.run_until_parked();
    assert_eq!(
        approvals(cx),
        0,
        "the card stayed after its command stopped"
    );
    assert!(cx.foreground_executor().block_test(stopped).is_err());
    assert!(records(cx).is_empty());

    let (_present, gone) = async_channel::bounded::<()>(1);
    let approved = install_for(cx, gone);
    answer_standalone(cx, "approve");
    assert_eq!(
        cx.foreground_executor().block_test(approved).unwrap(),
        OpResult::Done
    );
    assert_eq!(records(cx).len(), 1);

    let (present, gone) = async_channel::bounded::<()>(1);
    let removing = cx.update(|cx| {
        Workspace::dispatch_for(
            Op::Plugin(plugin_remove(ID, None)),
            Some(kg_core::Requester::new(gone)),
            cx,
        )
    });
    cx.run_until_parked();
    assert_eq!(approvals(cx), 1);
    drop(present);
    cx.run_until_parked();
    assert_eq!(
        approvals(cx),
        0,
        "the card stayed after its command stopped"
    );
    assert!(cx.foreground_executor().block_test(removing).is_err());
    assert_eq!(records(cx).len(), 1);
}

#[gpui::test]
fn installing_needs_a_person_with_or_without_a_thread(cx: &mut TestAppContext) {
    let plugin = plugin_dir();
    let source = plugin.path().display().to_string();
    open(cx, &[]);

    let standalone = plugin_op(cx, install(source.clone(), None, None));
    let approval = standalone_approval(cx);
    assert!(approval.detail.as_ref().is_some_and(|detail| {
        detail
            .powers
            .iter()
            .any(|power| power.contains("writes to your clipboard"))
    }));
    let invalid =
        cx.update(|cx| Workspace::answer_standalone(approval.id.clone(), "invented".into(), cx));
    assert!(cx.foreground_executor().block_test(invalid).is_err());
    assert_eq!(
        cx.read(|cx| Workspace::global(cx).read(cx).approvals().count()),
        1
    );
    answer_standalone(cx, "decline");
    assert!(cx.foreground_executor().block_test(standalone).is_err());
    assert!(records(cx).is_empty());

    let declined = plugin_op(cx, install(source.clone(), Some(thread()), None));
    let asked = answer(cx, "decline");
    assert_eq!(asked.title, format!("Install Echo 1.0.0 ({ID})?"));
    let root = dunce::canonicalize(plugin.path())
        .unwrap()
        .display()
        .to_string();
    let detail = asked.detail.expect("the card's parts");
    assert_eq!(detail.path.as_deref(), Some(root.as_str()));
    assert_eq!(
        detail.caution.as_deref(),
        Some("A folder on this computer is not pinned to a commit.")
    );
    assert_eq!(
        detail.powers,
        [
            "writes to your clipboard",
            "reads a folder you choose (Notes)",
            "adds tool echo that every agent sees",
            "adds tool broken that every agent sees",
            "adds tool hang that every agent sees",
            "adds tool secret that agents on tagged threads see",
            "adds tool peek that every agent sees",
        ]
    );
    assert!(cx.foreground_executor().block_test(declined).is_err());
    assert!(records(cx).is_empty());
    assert_eq!(tool_names(cx).1, ["skill_load"]);

    let approved = plugin_op(cx, install(source, Some(thread()), None));
    answer(cx, "approve");
    assert_eq!(
        cx.foreground_executor().block_test(approved).unwrap(),
        OpResult::Done
    );
    let [record] = records(cx).try_into().unwrap();
    assert_eq!(record.root, dunce::canonicalize(plugin.path()).unwrap());
    assert!(record.enabled && record.commit.is_none());
    assert_eq!(
        tool_names(cx).1,
        ["echo", "broken", "hang", "peek", "skill_load"]
    );
}

#[gpui::test]
fn a_sidecar_manifest_installs_and_the_card_lists_its_program(cx: &mut TestAppContext) {
    let plugin = plugin_dir();
    let mut value = sample_manifest();
    value["powers"]["fetch"] = json!([
        { "host": "http://127.0.0.1:47321", "methods": ["GET"] }
    ]);
    value["powers"]["sidecar"] = json!([{
        "program": "codium/bin/codium",
        "ports": [47321],
        "allowEnv": ["ELECTRON_OZONE_PLATFORM_HINT"]
    }]);
    write_plugin(plugin.path(), &value);
    let source = plugin.path().display().to_string();
    open(cx, &[]);

    let pending = plugin_op(cx, install(source, None, None));
    let approval = standalone_approval(cx);
    let detail = approval.detail.expect("the card's parts");
    assert!(
        detail.powers.iter().any(|power| power
            == "keeps codium/bin/codium running from its own data folder while kagan is open (ports 47321) (sets ELECTRON_OZONE_PLATFORM_HINT), with your files and this app's access"),
        "{:?}",
        detail.powers
    );
    answer_standalone(cx, "approve");
    assert_eq!(
        cx.foreground_executor().block_test(pending).unwrap(),
        OpResult::Done
    );
    assert_eq!(records(cx).len(), 1);
}

#[gpui::test]
fn git_installs_lock_to_a_commit_and_updates_ask_only_for_new_powers(cx: &mut TestAppContext) {
    let repo = git_plugin_repo("main");
    let first = git(repo.path(), &["rev-parse", "HEAD"]);
    let source = format!("git:{}@main", git_url(repo.path()));
    open(cx, &[]);

    install_approved(cx, source.clone());
    let [record] = records(cx).try_into().unwrap();
    assert_eq!(record.commit.as_deref(), Some(first.as_str()));
    assert!(record.root.ends_with(Path::new(&first).join("echo")));
    assert_eq!(record.source, source);
    assert_eq!(
        call(cx, "echo", json!({ "text": "hi" })).unwrap(),
        OpResult::ToolReply {
            text: format!("{ID} hi true"),
            is_error: false
        }
    );

    let update =
        |thread_id| plugin_update(kg_domain::UpdateTarget::One(PluginId(ID.into())), thread_id);
    assert_eq!(
        run(cx, Op::Plugin(update(None))).unwrap(),
        OpResult::Done,
        "the same commit needs no approval"
    );

    let mut grown = newer_manifest("1.1.0");
    grown["powers"]["run"] = json!([{ "program": "gh" }]);
    commit_plugin(repo.path(), &grown);
    let second = git(repo.path(), &["rev-parse", "HEAD"]);

    let declined = plugin_op(cx, update(None));
    answer_standalone(cx, "decline");
    assert!(cx.foreground_executor().block_test(declined).is_err());
    assert_eq!(records(cx)[0].commit.as_deref(), Some(first.as_str()));

    let updating = plugin_op(cx, update(Some(thread())));
    assert_eq!(
        answer(cx, "approve").title,
        format!("Update Echo to 1.1.0 ({ID})?")
    );
    cx.foreground_executor().block_test(updating).unwrap();
    let [record] = records(cx).try_into().unwrap();
    assert_eq!(record.commit.as_deref(), Some(second.as_str()));
    assert!(!loaded(cx), "an update drops the old load");
}

#[cfg(unix)]
#[gpui::test]
fn a_kept_git_checkout_folder_is_private(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt as _;

    let repo = git_plugin_repo("main");
    open(cx, &[]);
    install_approved(cx, format!("git:{}@main", git_url(repo.path())));
    let [record] = records(cx).try_into().unwrap();
    let kept = record.root.parent().expect("the kept checkout");
    let mode = std::fs::symlink_metadata(kept)
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o700, "{} is {mode:o}", kept.display());
}

#[test]
fn git_sources_need_a_ref() {
    for text in ["git:git@github.com:o/r", "git:https://example.com/r"] {
        let Err(error) = source::Source::parse(text) else {
            panic!("{text} parsed")
        };
        assert!(error.to_string().contains("needs a ref @<ref>"), "{error}");
    }
    assert!(source::Source::parse("git:git@github.com:o/r@v1").is_ok());
}

#[gpui::test]
fn powers_that_grow_on_disk_are_not_loaded_until_approved(cx: &mut TestAppContext) {
    let plugin = plugin_dir();
    open(cx, &[installed(plugin.path())]);

    let mut grown = sample_manifest();
    grown["powers"]["clipboard"]["read"] = json!(true);
    grown["powers"]["fetch"] = json!([{ "host": "api.github.com", "methods": ["POST"] }]);
    write_plugin(plugin.path(), &grown);
    run(cx, Op::Plugin(plugin_disable(ID))).unwrap();
    let error = run(cx, Op::Plugin(plugin_enable(ID))).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("needs approval for: talks to api.github.com (POST), reads your clipboard"),
        "{error}"
    );
    assert_eq!(tool_names(cx).1, ["skill_load"]);
    assert!(matches!(
        call(cx, "echo", json!({ "text": "hi" })),
        Err(OpError::NotFound(_))
    ));

    approve_update(cx);
    run(cx, Op::Plugin(plugin_enable(ID))).unwrap();
    assert_eq!(
        tool_names(cx).1,
        ["echo", "broken", "hang", "peek", "skill_load"]
    );
}

#[gpui::test]
fn a_restart_does_not_load_powers_nobody_approved(cx: &mut TestAppContext) {
    let plugin = plugin_dir();
    let mut record = installed(plugin.path());
    record.approved = serde_json::to_value(Grant::default()).unwrap();
    open(cx, &[record]);
    assert_eq!(tool_names(cx).1, ["skill_load"]);
    assert!(!loaded(cx));
}

#[gpui::test]
fn a_folder_setting_is_approved_by_a_person(cx: &mut TestAppContext) {
    let plugin = plugin_dir();
    let notes = tempfile::tempdir().unwrap();
    open(cx, &[installed(plugin.path())]);

    let declined = plugin_op(
        cx,
        config_set("notes", json!(notes.path().display().to_string()), None),
    );
    answer_standalone(cx, "decline");
    assert!(cx.foreground_executor().block_test(declined).is_err());

    let setting = plugin_op(
        cx,
        config_set(
            "notes",
            json!(notes.path().display().to_string()),
            Some(thread()),
        ),
    );
    let path = dunce::canonicalize(notes.path()).unwrap();
    assert_eq!(
        answer(cx, "approve").title,
        format!("Let Echo ({ID}) read a folder?")
    );
    cx.foreground_executor().block_test(setting).unwrap();
    assert_eq!(
        run(cx, config_get("notes")).unwrap(),
        OpResult::Setting(json!(path.display().to_string()))
    );
}

#[gpui::test]
fn an_update_that_adds_a_read_folder_asks_again(cx: &mut TestAppContext) {
    let plugin = plugin_dir();
    open(cx, &[installed(plugin.path())]);
    let folder = format!("~/{}", unique("added"));
    let mut grown = sample_manifest();
    grown["powers"]["read"] = json!([folder]);
    write_plugin(plugin.path(), &grown);
    run(cx, Op::Plugin(plugin_disable(ID))).unwrap();
    let error = run(cx, Op::Plugin(plugin_enable(ID))).unwrap_err();
    assert!(
        error.to_string().contains(&format!("reads {folder}")),
        "{error}"
    );
    approve_update(cx);
}

#[gpui::test]
fn disabling_while_a_folder_waits_for_approval_keeps_it_disabled(cx: &mut TestAppContext) {
    let plugin = plugin_dir();
    let notes = tempfile::tempdir().unwrap();
    open(cx, &[installed(plugin.path())]);

    let setting = plugin_op(
        cx,
        config_set(
            "notes",
            json!(notes.path().display().to_string()),
            Some(thread()),
        ),
    );
    run(cx, Op::Plugin(plugin_disable(ID))).unwrap();
    answer(cx, "approve");
    let error = cx.foreground_executor().block_test(setting).unwrap_err();
    assert!(
        error.to_string().contains("changed while this was saving"),
        "{error}"
    );

    let [record] = records(cx).try_into().unwrap();
    assert!(
        !record.enabled,
        "the approval must not re-enable the plugin"
    );
    let approved: Grant = serde_json::from_value(record.approved).unwrap();
    assert!(
        !approved.paths.contains_key("notes"),
        "a disabled plugin does not take the folder that was still saving"
    );
    assert_eq!(stored_value(cx, "notes"), None);
}

#[gpui::test]
fn a_save_held_across_reload_does_not_persist(cx: &mut TestAppContext) {
    let plugin = plugin_dir();
    open(cx, &[installed(plugin.path())]);
    let before = activation_of(cx);
    let release = hold_at(cx, Hold::Write);
    let setting = plugin_op(cx, config_set("sounds", json!(false), None));
    let reloading = plugin_op(cx, plugin_reload(ID, None));
    release.try_send(()).unwrap();
    cx.foreground_executor().block_test(reloading).unwrap();
    assert_ne!(activation_of(cx), before);
    let error = cx.foreground_executor().block_test(setting).unwrap_err();
    assert!(
        error.to_string().contains("changed while this was saving"),
        "{error}"
    );
    assert_eq!(
        run(cx, config_get("sounds")).unwrap(),
        OpResult::Setting(json!(true))
    );
    assert_eq!(stored_value(cx, "sounds"), None);
}

#[gpui::test]
fn a_save_held_across_disable_and_enable_does_not_persist(cx: &mut TestAppContext) {
    let plugin = plugin_dir();
    open(cx, &[installed(plugin.path())]);
    let release = hold_at(cx, Hold::Write);
    let setting = plugin_op(cx, config_set("sounds", json!(false), None));
    let disabling = plugin_op(cx, plugin_disable(ID));
    let enabling = plugin_op(cx, plugin_enable(ID));
    release.try_send(()).unwrap();
    cx.foreground_executor().block_test(disabling).unwrap();
    cx.foreground_executor().block_test(enabling).unwrap();
    assert!(cx.foreground_executor().block_test(setting).is_err());
    assert_eq!(stored_value(cx, "sounds"), None);
    assert_eq!(
        run(cx, config_get("sounds")).unwrap(),
        OpResult::Setting(json!(true))
    );
}

#[gpui::test]
fn a_folder_save_queued_across_reload_does_not_persist(cx: &mut TestAppContext) {
    let plugin = plugin_dir();
    open(cx, &[installed(plugin.path())]);
    let (release, setting, _notes) = queue_folder(cx);
    let reloading = plugin_op(cx, plugin_reload(ID, None));
    release.try_send(()).unwrap();
    cx.foreground_executor().block_test(reloading).unwrap();
    assert!(cx.foreground_executor().block_test(setting).is_err());
    assert_folder_did_not_land(cx);
}

#[gpui::test]
fn a_failed_update_leaves_a_running_plugin_active(cx: &mut TestAppContext) {
    let plugin = plugin_dir();
    open(cx, &[installed(plugin.path())]);
    let before = activation_of(cx);
    assert!(before.is_some());
    let removed = cx.update(|cx| {
        Workspace::global(cx)
            .read(cx)
            .remove_plugin(PluginId(ID.into()))
    });
    cx.foreground_executor().block_test(removed).unwrap();
    let error = run(
        cx,
        Op::Plugin(plugin_update(
            kg_domain::UpdateTarget::One(PluginId(ID.into())),
            None,
        )),
    )
    .unwrap_err();
    assert!(error.to_string().contains("plugin was removed"), "{error}");
    assert_eq!(activation_of(cx), before);
}

#[gpui::test]
fn a_folder_save_queued_across_update_does_not_persist(cx: &mut TestAppContext) {
    let plugin = plugin_dir();
    open(cx, &[installed(plugin.path())]);
    let (release, setting, _notes) = queue_folder(cx);
    let updating = plugin_op(
        cx,
        plugin_update(kg_domain::UpdateTarget::One(PluginId(ID.into())), None),
    );
    release.try_send(()).unwrap();
    cx.foreground_executor().block_test(updating).unwrap();
    assert!(cx.foreground_executor().block_test(setting).is_err());
    assert_folder_did_not_land(cx);
}

#[gpui::test]
fn a_folder_save_queued_across_disable_and_enable_does_not_persist(cx: &mut TestAppContext) {
    let plugin = plugin_dir();
    open(cx, &[installed(plugin.path())]);
    let (release, setting, _notes) = queue_folder(cx);
    let disabling = plugin_op(cx, plugin_disable(ID));
    let enabling = plugin_op(cx, plugin_enable(ID));
    release.try_send(()).unwrap();
    cx.foreground_executor().block_test(disabling).unwrap();
    cx.foreground_executor().block_test(enabling).unwrap();
    assert!(cx.foreground_executor().block_test(setting).is_err());
    assert_folder_did_not_land(cx);
    let [record] = records(cx).try_into().unwrap();
    assert!(record.enabled);
}

#[gpui::test]
fn a_folder_save_on_the_new_activation_survives_enable(cx: &mut TestAppContext) {
    let plugin = plugin_dir();
    let mut installed = installed(plugin.path());
    installed.enabled = false;
    open(cx, &[installed]);
    let release = hold_at(cx, Hold::Activation);
    let enabling = plugin_op(cx, plugin_enable(ID));
    let (_notes, path) = save_notes_now(cx);
    release.try_send(()).unwrap();
    cx.foreground_executor().block_test(enabling).unwrap();
    assert_folder_landed(cx, &path);
    let [record] = records(cx).try_into().unwrap();
    assert!(record.enabled);
}

#[gpui::test]
fn a_folder_save_on_the_new_activation_survives_reload(cx: &mut TestAppContext) {
    let plugin = plugin_dir();
    open(cx, &[installed(plugin.path())]);
    let before = activation_of(cx);
    let release = hold_at(cx, Hold::Activation);
    let reloading = plugin_op(cx, plugin_reload(ID, None));
    assert_ne!(activation_of(cx), before);
    let (_notes, path) = save_notes_now(cx);
    release.try_send(()).unwrap();
    cx.foreground_executor().block_test(reloading).unwrap();
    assert_folder_landed(cx, &path);
}

#[gpui::test]
fn a_folder_save_on_the_new_activation_survives_disable(cx: &mut TestAppContext) {
    let plugin = plugin_dir();
    open(cx, &[installed(plugin.path())]);
    let release = hold_at(cx, Hold::Lifecycle);
    let disabling = plugin_op(cx, plugin_disable(ID));
    let enabling = plugin_op(cx, plugin_enable(ID));
    cx.foreground_executor().block_test(enabling).unwrap();
    let (_notes, path) = save_notes_now(cx);
    release.try_send(()).unwrap();
    cx.foreground_executor().block_test(disabling).unwrap();
    assert_folder_landed(cx, &path);
}

#[gpui::test]
fn a_folder_save_held_across_remove_and_reinstall_does_not_persist(cx: &mut TestAppContext) {
    let plugin = plugin_dir();
    let notes = tempfile::tempdir().unwrap();
    let path = dunce::canonicalize(notes.path()).unwrap();
    open(cx, &[installed(plugin.path())]);
    let release = hold_at(cx, Hold::Commit);
    let setting = set_notes(cx, &notes);
    answer(cx, "approve");
    cx.run_until_parked();
    let removing = plugin_op(cx, plugin_remove(ID, Some(thread())));
    answer(cx, "approve");
    cx.foreground_executor().block_test(removing).unwrap();
    release.try_send(()).unwrap();
    let installing = plugin_op(
        cx,
        install(plugin.path().display().to_string(), Some(thread()), None),
    );
    answer(cx, "approve");
    cx.foreground_executor().block_test(installing).unwrap();
    assert!(cx.foreground_executor().block_test(setting).is_err());
    let [record] = records(cx).try_into().unwrap();
    let approved: Grant = serde_json::from_value(record.approved).unwrap();
    assert_ne!(approved.paths.get("notes"), Some(&path));
    assert_eq!(stored_value(cx, "notes"), None);
}

#[gpui::test]
fn a_folder_save_keeps_the_activation_and_a_decline_stores_nothing(cx: &mut TestAppContext) {
    let plugin = plugin_dir();
    let notes = tempfile::tempdir().unwrap();
    open(cx, &[installed(plugin.path())]);
    let before = activation_of(cx);
    let setting = set_notes(cx, &notes);
    answer(cx, "approve");
    cx.foreground_executor().block_test(setting).unwrap();
    assert_eq!(activation_of(cx), before);
    assert!(stored_value(cx, "notes").is_some());

    let again = set_notes(cx, &notes);
    answer(cx, "decline");
    assert!(cx.foreground_executor().block_test(again).is_err());
    assert_eq!(activation_of(cx), before);
}

#[gpui::test]
fn a_folder_approved_while_an_update_waits_is_kept(cx: &mut TestAppContext) {
    let plugin = plugin_dir();
    let notes = tempfile::tempdir().unwrap();
    let path = dunce::canonicalize(notes.path()).unwrap();
    open(cx, &[installed(plugin.path())]);

    let mut grown = sample_manifest();
    grown["powers"]["run"] = json!([{ "program": "gh" }]);
    write_plugin(plugin.path(), &grown);
    let updating = plugin_op(
        cx,
        plugin_update(
            kg_domain::UpdateTarget::One(PluginId(ID.into())),
            Some(thread()),
        ),
    );
    let setting = set_notes(cx, &notes);
    let Ok(OpResult::Interactions(pending)) =
        run(cx, Op::Thread(ThreadOp::Interactions { id: thread() }))
    else {
        panic!("interactions")
    };
    let folder = pending
        .iter()
        .find(|interaction| interaction.title.contains("read a folder"))
        .unwrap();
    let update = pending
        .iter()
        .find(|interaction| interaction.title.starts_with("Update"))
        .unwrap();
    for interaction in [folder, update] {
        let answered = cx.update(|cx| {
            Workspace::answer(&thread(), interaction.id.clone(), "approve".into(), cx)
        });
        cx.run_until_parked();
        cx.foreground_executor().block_test(answered).unwrap();
    }
    cx.foreground_executor().block_test(setting).unwrap();
    cx.foreground_executor().block_test(updating).unwrap();

    let [record] = records(cx).try_into().unwrap();
    let approved: Grant = serde_json::from_value(record.approved).unwrap();
    assert_eq!(approved.powers.run.len(), 1, "the update committed");
    assert_eq!(approved.paths.get("notes"), Some(&path));
}

#[gpui::test]
fn reload_and_dev_wait_for_app_approval_for_added_powers(cx: &mut TestAppContext) {
    let plugin = plugin_dir();
    open(cx, &[installed(plugin.path())]);
    let mut changed = sample_manifest();
    changed["powers"]["clipboard"]["read"] = true.into();
    std::fs::write(
        plugin.path().join(crate::manifest::FILE),
        changed.to_string(),
    )
    .unwrap();
    let declined = plugin_op(cx, plugin_reload(ID, None));
    let approval = standalone_approval(cx);
    assert!(approval.detail.as_ref().is_some_and(|detail| {
        detail
            .powers
            .iter()
            .any(|p| p.contains("reads your clipboard"))
    }));
    assert_eq!(approval.options[0].label, "Cancel");
    answer_standalone(cx, "decline");
    assert!(cx.foreground_executor().block_test(declined).is_err());
    let pending = plugin_op(cx, plugin_reload(ID, Some(thread())));
    assert!(answer(cx, "decline").detail.is_some_and(|detail| {
        detail
            .powers
            .iter()
            .any(|power| power.contains("reads your clipboard"))
    }));
    assert!(cx.foreground_executor().block_test(pending).is_err());
    let pending = plugin_op(
        cx,
        PluginOp::Dev {
            path: plugin.path().into(),
            thread_id: Some(thread()),
        },
    );
    assert!(answer(cx, "approve").detail.is_some_and(|detail| {
        detail
            .powers
            .iter()
            .any(|power| power.contains("reads your clipboard"))
    }));
    assert!(matches!(
        cx.foreground_executor().block_test(pending).unwrap(),
        OpResult::Plugins(_)
    ));
    assert_eq!(
        run(cx, Op::Plugin(plugin_reload(ID, None))).unwrap(),
        OpResult::Done
    );
    let removing = plugin_op(cx, plugin_remove(ID, None));
    answer_standalone(cx, "approve");
    cx.foreground_executor().block_test(removing).unwrap();
    assert!(
        plugin.path().join("main.js").exists(),
        "removal keeps the local source"
    );
    assert_eq!(
        run(cx, Op::Plugin(PluginOp::List)).unwrap(),
        OpResult::Plugins(Vec::new())
    );
}

#[gpui::test]
fn removing_a_plugin_waits_for_a_person(cx: &mut TestAppContext) {
    let plugin = plugin_dir();
    open(cx, &[installed(plugin.path())]);
    let removing = plugin_op(cx, plugin_remove(ID, Some(thread())));
    assert_eq!(answer(cx, "decline").title, format!("Remove “{ID}”?"));
    let error = cx.foreground_executor().block_test(removing).unwrap_err();
    assert!(
        error
            .to_string()
            .contains(&format!("declined: Remove “{ID}”?")),
        "{error}"
    );
    assert_eq!(records(cx).len(), 1);

    let removing = plugin_op(cx, plugin_remove(ID, Some(thread())));
    answer(cx, "approve");
    assert_eq!(
        cx.foreground_executor().block_test(removing).unwrap(),
        OpResult::Done
    );
    assert!(records(cx).is_empty());
}

#[gpui::test]
fn removing_a_plugin_defers_and_retries_store_delete_past_the_drop_turn(cx: &mut TestAppContext) {
    let plugin = plugin_dir();
    open(cx, &[installed(plugin.path())]);
    let dropped = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mark_drop = dropped.clone();
    cx.update(|cx| {
        let host = crate::PluginHost::global(cx);
        host.update(cx, |host, _| {
            host.set_drop_pages(std::sync::Arc::new(move |_, _| {
                mark_drop.store(true, std::sync::atomic::Ordering::Relaxed);
            }));
        });
    });
    let attempts = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = attempts.clone();
    cx.update(|cx| {
        crate::set_store_remover(cx, move |_, done| {
            let n = count.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
            done(if n < 3 {
                crate::StoreRemoveResult::InUse
            } else {
                crate::StoreRemoveResult::Removed
            });
        });
    });
    let data = cx.update(|cx| {
        crate::PluginHost::global(cx)
            .read(cx)
            .plugin_data(&PluginId(ID.into()))
    });
    crate::keep_store(&data, "board").expect("store");
    let removing = plugin_op(cx, plugin_remove(ID, None));
    answer_standalone(cx, "approve");
    cx.run_until_parked();
    assert!(
        dropped.load(std::sync::atomic::Ordering::Relaxed),
        "pages drop in the remove turn"
    );
    assert_eq!(
        attempts.load(std::sync::atomic::Ordering::Relaxed),
        0,
        "remove_data_store waits for the native release after drop"
    );
    assert!(
        crate::web_store::store_dir(&data, "board")
            .join("store.id")
            .is_file(),
        "store.id stays until WebKit accepts the delete"
    );
    cx.executor().advance_clock(
        crate::web_store::RELEASE_WAIT
            .checked_sub(Duration::from_millis(1))
            .expect("release wait"),
    );
    cx.run_until_parked();
    assert_eq!(
        attempts.load(std::sync::atomic::Ordering::Relaxed),
        0,
        "still inside the release wait"
    );
    cx.executor().advance_clock(Duration::from_millis(1));
    cx.run_until_parked();
    assert_eq!(
        attempts.load(std::sync::atomic::Ordering::Relaxed),
        1,
        "first attempt after the release wait"
    );
    assert!(
        crate::web_store::store_dir(&data, "board")
            .join("store.id")
            .is_file(),
        "InUse keeps store.id for a retry"
    );
    cx.executor().advance_clock(Duration::from_secs(3));
    cx.run_until_parked();
    assert_eq!(
        cx.foreground_executor().block_test(removing).unwrap(),
        OpResult::Done
    );
    assert_eq!(
        attempts.load(std::sync::atomic::Ordering::Relaxed),
        3,
        "retries InUse until Removed"
    );
    assert!(
        !crate::web_store::store_dir(&data, "board")
            .join("store.id")
            .is_file(),
        "store.id clears only after WebKit accepts the delete"
    );
}

#[gpui::test]
fn reload_stops_when_the_plugin_was_removed(cx: &mut TestAppContext) {
    let plugin = plugin_dir();
    open(cx, &[installed(plugin.path())]);
    let release = hold_at(cx, Hold::Keep);
    let reloading = plugin_op(cx, plugin_reload(ID, None));
    let removing = plugin_op(cx, plugin_remove(ID, None));
    answer_standalone(cx, "approve");
    cx.foreground_executor().block_test(removing).unwrap();
    release.try_send(()).unwrap();
    assert_eq!(
        cx.foreground_executor()
            .block_test(reloading)
            .unwrap_err()
            .to_string(),
        "plugin was removed"
    );
    assert!(records(cx).is_empty());
}

#[gpui::test]
fn cancel_stops_a_git_install_and_leaves_nothing_staged(cx: &mut TestAppContext) {
    let data = tempfile::tempdir().unwrap();
    let path = data.path().to_path_buf();
    open_kept(cx, &path, data, &[]);
    // A server that takes the connection and never answers, so git waits on it.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let mut held = Vec::new();
        for stream in listener.incoming().flatten() {
            held.push(stream);
        }
    });
    let install = cx.update(|cx| {
        Workspace::dispatch(
            Op::Plugin(PluginOp::Install {
                source: format!("git:http://127.0.0.1:{port}/plugin.git@main"),
                plugin: None,
                thread_id: None,
            }),
            cx,
        )
    });
    // The test executor runs the git step on this thread, where it would wait on the server for
    // ever. So run one task at a time until the install can be stopped, then run Cancel at once:
    // it acts on its first poll, before the git step gets the thread.
    let host = cx.update(|cx| crate::PluginHost::global(cx));
    while !cx.read(|cx| host.read(cx).stoppable()) {
        assert!(
            cx.executor().tick(),
            "the install never reached its git step"
        );
    }
    let cancelled =
        futures::FutureExt::now_or_never(crate::ops::run(&host, PluginOp::CancelInstall, None))
            .expect("Cancel answers at once");
    assert!(matches!(cancelled, Ok(OpResult::Done)), "{cancelled:?}");
    let error = cx.foreground_executor().block_test(install).unwrap_err();
    assert_eq!(error, OpError::Failed("the install was stopped".into()));
    let plugins = path.join("plugins");
    let left = std::fs::read_dir(&plugins).map_or(0, Iterator::count);
    assert_eq!(
        left,
        0,
        "no staging folder is left in {}",
        plugins.display()
    );
}

#[gpui::test]
fn the_plugin_list_hides_a_token_in_a_git_source(cx: &mut TestAppContext) {
    let plugin = plugin_dir();
    write_plugin(plugin.path(), &sample_manifest());
    let record = Plugin {
        source: "git:https://user:tok3n@example.com/acme/echo.git@main".into(),
        ..plugin_record(
            plugin.path(),
            PluginId(ID.into()),
            json!({"powers": {}, "downloads": {}}),
        )
    };
    open(cx, &[record]);
    let OpResult::Plugins(list) = run(cx, Op::Plugin(PluginOp::List)).unwrap() else {
        panic!("list returned no plugins");
    };
    assert_eq!(list.len(), 1);
    assert!(list[0].source.starts_with("git:"), "{}", list[0].source);
    assert!(!list[0].source.contains("tok3n"), "{}", list[0].source);
}

#[gpui::test]
fn a_plugin_that_did_not_start_says_why_when_listed(cx: &mut TestAppContext) {
    // An install from before the refusal: its manifest still declares a toolbar.
    let plugin = plugin_dir();
    let mut old = sample_manifest();
    old["ui"] = json!({"toolbar": [{"id": "canvas-open", "view": "CanvasButton"}]});
    std::fs::write(plugin.path().join(crate::manifest::FILE), old.to_string()).unwrap();
    let record = plugin_record(
        plugin.path(),
        PluginId(ID.into()),
        json!({"powers": {}, "downloads": {}}),
    );
    open(cx, &[record]);
    let OpResult::Plugins(list) = run(cx, Op::Plugin(PluginOp::List)).unwrap() else {
        panic!("list returned no plugins");
    };
    let error = list[0]
        .error
        .as_deref()
        .expect("the start failure is listed");
    assert!(error.contains("toolbar"), "{error}");
}

#[gpui::test]
fn a_second_install_is_refused_while_one_waits_for_approval(cx: &mut TestAppContext) {
    let plugin = plugin_dir();
    open(cx, &[]);
    let source = plugin.path().display().to_string();
    let first = plugin_op(cx, install(source.clone(), None, None));
    let second = plugin_op(cx, install(source, None, None));
    let error = cx
        .foreground_executor()
        .block_test(second)
        .unwrap_err()
        .to_string();
    assert!(error.contains("already installing"), "{error}");
    answer_standalone(cx, "approve");
    assert_eq!(
        cx.foreground_executor().block_test(first).unwrap(),
        OpResult::Done
    );
    assert!(installing_now(cx).is_none(), "the slot is free again");
}

#[gpui::test]
fn a_failed_store_delete_keeps_its_id_and_says_why(cx: &mut TestAppContext) {
    cx.update(|cx| {
        crate::set_store_remover(cx, |_, done| {
            done(crate::StoreRemoveResult::Failed(
                "the store is locked".into(),
            ));
        });
    });
    let removal = cx
        .foreground_executor()
        .block_test(crate::web_store::remove_web_stores(vec![[7; 16]]));
    assert!(removal.removed.is_empty(), "a failed delete keeps store.id");
    assert_eq!(
        removal.warnings,
        vec![
            "the plugin is removed, but its page store was not deleted: the store is locked"
                .to_owned()
        ]
    );
}

#[gpui::test]
fn outdated_lists_a_git_plugin_behind_its_ref_and_update_all_moves_it(cx: &mut TestAppContext) {
    let repo = git_plugin_repo("main");
    let first = git(repo.path(), &["rev-parse", "HEAD"]);
    install_git_repo(cx, repo.path(), "main");
    assert_eq!(
        run(cx, Op::Plugin(PluginOp::Outdated)).unwrap(),
        OpResult::Outdated {
            plugins: vec![],
            failed: vec![]
        },
        "a plugin on its newest commit is not behind"
    );

    commit_plugin(repo.path(), &newer_manifest("1.1.0"));
    let second = git(repo.path(), &["rev-parse", "HEAD"]);
    assert_eq!(
        run(cx, Op::Plugin(PluginOp::Outdated)).unwrap(),
        OpResult::Outdated {
            plugins: vec![OutdatedPlugin {
                id: PluginId(ID.into()),
                name: "Echo".into(),
                current: first.clone(),
                latest: second.clone(),
            }],
            failed: vec![]
        }
    );
    assert_eq!(records(cx)[0].commit.as_deref(), Some(first.as_str()));

    assert_eq!(
        run(
            cx,
            Op::Plugin(plugin_update(kg_domain::UpdateTarget::All, None))
        )
        .unwrap(),
        OpResult::Updated {
            updated: vec![PluginId(ID.into())],
            failed: vec![],
            needs_approval: vec![],
        }
    );
    assert_eq!(records(cx)[0].commit.as_deref(), Some(second.as_str()));
}

fn assert_not_behind(cx: &mut TestAppContext, message: &str) {
    assert_eq!(
        run(cx, Op::Plugin(PluginOp::Outdated)).unwrap(),
        OpResult::Outdated {
            plugins: vec![],
            failed: vec![]
        },
        "{message}"
    );
}

#[gpui::test]
fn a_plugin_pinned_to_a_commit_is_not_checked(cx: &mut TestAppContext) {
    let repo = git_plugin_repo("main");
    let first = git(repo.path(), &["rev-parse", "HEAD"]);
    install_git_repo(cx, repo.path(), &first);
    commit_plugin(repo.path(), &newer_manifest("1.1.0"));
    assert_not_behind(cx, "a commit-pinned plugin is not behind");
}

#[gpui::test]
fn outdated_checks_a_branch_whose_name_looks_like_a_hash(cx: &mut TestAppContext) {
    let repo = git_plugin_repo("cafe123");
    install_git_repo(cx, repo.path(), "cafe123");
    commit_plugin(repo.path(), &newer_manifest("1.1.0"));
    let second = git(repo.path(), &["rev-parse", "HEAD"]);
    let OpResult::Outdated { plugins, failed } = run(cx, Op::Plugin(PluginOp::Outdated)).unwrap()
    else {
        panic!("outdated")
    };
    assert!(failed.is_empty(), "{failed:?}");
    assert_eq!(plugins.len(), 1, "a branch named like a hash was skipped");
    assert_eq!(plugins[0].latest, second);
}

#[gpui::test]
fn an_annotated_tag_pin_is_not_behind(cx: &mut TestAppContext) {
    let repo = git_plugin_repo("main");
    git(repo.path(), &["tag", "-a", "v1", "-m", "release"]);
    install_git_repo(cx, repo.path(), "v1");
    commit_plugin(repo.path(), &newer_manifest("1.1.0"));
    assert_not_behind(
        cx,
        "the tag still names the first commit, so nothing is behind",
    );
}

#[gpui::test]
fn a_plugin_whose_remote_is_gone_is_reported_not_hidden(cx: &mut TestAppContext) {
    let repo = git_plugin_repo("main");
    install_git_repo(cx, repo.path(), "main");
    // Move the repo away instead of deleting it: git's read-only object files do not delete on Windows.
    let elsewhere = tempfile::tempdir().unwrap();
    let moved = elsewhere.path().join("moved");
    std::fs::rename(repo.path(), &moved).unwrap();
    assert!(!repo.path().exists());
    let OpResult::Outdated { plugins, failed } = run(cx, Op::Plugin(PluginOp::Outdated)).unwrap()
    else {
        panic!("outdated")
    };
    assert!(plugins.is_empty());
    assert_eq!(
        failed.len(),
        1,
        "a gone remote was not reported: {failed:?}"
    );
    assert!(failed[0].starts_with(ID), "{failed:?}");
}

#[gpui::test]
fn update_all_reports_a_plugin_that_needs_approval_and_leaves_it(cx: &mut TestAppContext) {
    let repo = git_plugin_repo("main");
    let first = git(repo.path(), &["rev-parse", "HEAD"]);
    install_git_repo(cx, repo.path(), "main");

    let mut grown = newer_manifest("1.1.0");
    grown["powers"]["run"] = json!([{ "program": "gh" }]);
    commit_plugin(repo.path(), &grown);
    assert_eq!(
        run(
            cx,
            Op::Plugin(plugin_update(kg_domain::UpdateTarget::All, None))
        )
        .unwrap(),
        OpResult::Updated {
            updated: vec![],
            failed: vec![],
            needs_approval: vec![PluginId(ID.into())],
        }
    );
    assert_eq!(records(cx)[0].commit.as_deref(), Some(first.as_str()));
}

#[gpui::test]
fn an_uninstalled_plugins_held_store_is_deleted_by_the_retry(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let orphan = PluginId("gone.plugin".into());
    let data = kg_core::plugin_data_dir(dir.path(), &orphan);
    crate::keep_store(&data, "board").unwrap();
    let store = crate::web_store::store_dir(&data, "board");
    cx.update(|cx| {
        crate::set_store_remover(cx, |_, done| done(crate::StoreRemoveResult::Removed));
    });
    let root = dir.path().to_path_buf();
    cx.update(|cx| {
        cx.spawn(async move |_| {
            crate::web_store::retry_orphan_stores(&root, &std::collections::BTreeSet::new()).await;
        })
        .detach();
    });
    cx.run_until_parked();
    assert!(!store.exists(), "{}", store.display());
}
