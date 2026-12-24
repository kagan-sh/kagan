use std::path::Path;
use std::time::Duration;

use gpui::TestAppContext;
use kg_domain::{Op, OpResult, PluginId, PreferenceOp, prefs};
use serde_json::json;

use super::{
    PluginHostGlobal, hold_at, installed, installed_at, open_kept_mode, plugin_dir, records, run,
    sample_manifest, set_safe_mode, write_plugin,
};

const ID: &str = "dev.test.safe";

const SCRIPT: &str = r#"
import { writeFile } from "fs/promises";
import { setStatus } from "kagan/host";

writeFile("ran.txt", "ran").catch(() => {});
setStatus("42%");
"#;

fn status_plugin() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let mut manifest = sample_manifest();
    manifest["id"] = json!(ID);
    manifest["ui"] = json!({ "status": { "title": "Usage" } });
    write_plugin(dir.path(), &manifest);
    std::fs::write(dir.path().join("main.js"), SCRIPT).unwrap();
    dir
}

fn data_dir(data: &Path) -> std::path::PathBuf {
    kg_core::plugin_data_dir(data, &PluginId(ID.into()))
}

fn proof(data: &Path) -> std::path::PathBuf {
    data_dir(data).join("ran.txt")
}

fn status_items(cx: &mut TestAppContext) -> usize {
    cx.read(|cx| crate::PluginStrip::global(cx).map_or(0, |strip| strip.read(cx).items().count()))
}

fn wait_for_status(cx: &mut TestAppContext, count: usize) {
    for _ in 0..1000 {
        cx.run_until_parked();
        if status_items(cx) == count {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("status items stayed at {}", status_items(cx));
}

fn host_active(cx: &mut TestAppContext) -> usize {
    cx.read(|cx| cx.global::<PluginHostGlobal>().0.read(cx).active.len())
}

#[gpui::test]
fn safe_mode_flag_never_runs_the_script_and_keeps_grants_and_data(cx: &mut TestAppContext) {
    let plugin = status_plugin();
    let record = installed_at(plugin.path());
    let approved = record.approved.clone();
    let data = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(data_dir(data.path())).unwrap();
    std::fs::write(data_dir(data.path()).join("kept.txt"), "kept").unwrap();
    let keep = tempfile::tempdir().unwrap();
    let path = data.path().to_path_buf();
    open_kept_mode(cx, &path, keep, &[record], true);

    assert!(!super::loaded(cx));
    assert_eq!(status_items(cx), 0);
    assert_eq!(host_active(cx), 0);
    assert!(!proof(data.path()).exists(), "main.js ran in safe mode");
    assert_eq!(
        std::fs::read_to_string(data_dir(data.path()).join("kept.txt")).unwrap(),
        "kept"
    );
    assert!(cx.update(|cx| crate::contributions(cx).unwrap().is_empty()));
    let kept = records(cx);
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].id, PluginId(ID.into()));
    assert_eq!(kept[0].approved, approved);
    assert!(kept[0].enabled);
    assert!(
        cx.update(|cx| crate::PluginHost::global(cx).read(cx).safe_mode()),
        "safe mode flag was not recorded"
    );
}

#[gpui::test]
fn the_safe_mode_preference_blocks_at_boot_and_switches_live(cx: &mut TestAppContext) {
    let plugin = status_plugin();
    let record = installed_at(plugin.path());
    let approved = record.approved.clone();
    let data = tempfile::tempdir().unwrap();
    {
        let store = kg_store::Store::open(data.path().join("kagan.sqlite3")).unwrap();
        store
            .set_setting(prefs::PLUGIN_SAFE_MODE, &json!(true))
            .unwrap();
    }
    let keep = tempfile::tempdir().unwrap();
    let path = data.path().to_path_buf();
    open_kept_mode(cx, &path, keep, &[record], false);
    assert!(!super::loaded(cx));
    assert_eq!(status_items(cx), 0);
    assert!(!proof(data.path()).exists());

    run(
        cx,
        Op::Preference(PreferenceOp::Set {
            key: prefs::PLUGIN_SAFE_MODE.into(),
            value: json!(false),
        }),
    )
    .unwrap();
    wait_for_status(cx, 1);
    assert_eq!(host_active(cx), 1);
    for _ in 0..1000 {
        cx.run_until_parked();
        if proof(data.path()).exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        proof(data.path()).exists(),
        "main.js did not run after resume"
    );

    run(
        cx,
        Op::Preference(PreferenceOp::Set {
            key: prefs::PLUGIN_SAFE_MODE.into(),
            value: json!(true),
        }),
    )
    .unwrap();
    cx.run_until_parked();
    assert_eq!(status_items(cx), 0);
    assert_eq!(host_active(cx), 0);
    let kept = records(cx);
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].approved, approved);
    let OpResult::Setting(value) = run(
        cx,
        Op::Preference(PreferenceOp::Get {
            key: prefs::PLUGIN_SAFE_MODE.into(),
        }),
    )
    .unwrap() else {
        panic!("preference")
    };
    assert_eq!(value, json!(true));
}

#[gpui::test]
fn a_finished_resume_from_an_earlier_toggle_does_not_unpause_a_later_resume(
    cx: &mut TestAppContext,
) {
    let plugin = plugin_dir();
    let record = installed(plugin.path());
    let data = tempfile::tempdir().unwrap();
    let keep = tempfile::tempdir().unwrap();
    let path = data.path().to_path_buf();
    open_kept_mode(cx, &path, keep, &[record], false);
    set_safe_mode(cx, true);
    assert_eq!(host_active(cx), 0);

    let first = hold_at(cx, crate::host::Hold::Activation);
    set_safe_mode(cx, false);
    assert_eq!(host_active(cx), 1);
    set_safe_mode(cx, true);
    assert_eq!(host_active(cx), 0);

    let second = hold_at(cx, crate::host::Hold::Activation);
    set_safe_mode(cx, false);
    assert_eq!(host_active(cx), 1);
    let _ = first.try_send(());
    cx.run_until_parked();
    assert!(
        cx.read(|cx| cx.global::<PluginHostGlobal>().0.read(cx).plugins_paused()),
        "an earlier resume unpaused the host"
    );
    let _ = second.try_send(());
    cx.run_until_parked();
    assert!(!cx.read(|cx| cx.global::<PluginHostGlobal>().0.read(cx).plugins_paused()));
}

#[gpui::test]
fn safe_mode_flag_leaves_orphan_web_stores_untouched(cx: &mut TestAppContext) {
    let data = tempfile::tempdir().unwrap();
    let orphan = PluginId("gone.plugin".into());
    let orphan_data = kg_core::plugin_data_dir(data.path(), &orphan);
    crate::keep_store(&orphan_data, "board").unwrap();
    let store = crate::web_store::store_dir(&orphan_data, "board").join("store.id");

    let called = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let called_hook = std::sync::Arc::clone(&called);
    cx.update(|cx| {
        crate::set_store_remover(cx, move |_, done| {
            called_hook.store(true, std::sync::atomic::Ordering::Relaxed);
            done(crate::StoreRemoveResult::Removed);
        });
    });

    let keep = tempfile::tempdir().unwrap();
    let path = data.path().to_path_buf();
    open_kept_mode(cx, &path, keep, &[], true);

    assert!(
        !called.load(std::sync::atomic::Ordering::Relaxed),
        "safe mode tried to delete an orphan web store at boot"
    );
    assert!(store.is_file(), "safe mode deleted {}", store.display());
}
