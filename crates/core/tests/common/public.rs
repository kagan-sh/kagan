use std::path::Path;

use super::kg_core::test_support::TestAppContext;
use kg_domain::*;
#[cfg(unix)]
use serde_json::json;

#[cfg(unix)]
pub(crate) fn install_plugin(dir: &Path, enabled: bool) {
    let root = dir.join("demo-plugin");
    let skill = root.join("skills/demo");
    std::fs::create_dir_all(&skill).unwrap();
    std::fs::write(
        skill.join("SKILL.md"),
        "---\nname: demo\ndescription: A demo skill.\n---\n\nDo the demo.\n",
    )
    .unwrap();
    std::fs::write(skill.join("notes.md"), "notes\n").unwrap();
    let store = kg_store::Store::open(dir.join("kagan.sqlite3")).unwrap();
    let id = PluginId("demo-plugin".into());
    if store.plugins().unwrap().iter().any(|row| row.id == id) {
        store.set_plugin_enabled(&id, enabled).unwrap();
        return;
    }
    store
        .insert_plugin(&Plugin {
            id,
            root: dunce::canonicalize(&root).unwrap(),
            source: "test".into(),
            commit: None,
            enabled,
            approved: json!({}),
            skills: vec!["skills/demo".into()],
            error: None,
            note: None,
        })
        .unwrap();
}

pub(crate) fn idle_thread(id: &str, project: ProjectId) -> Thread {
    Thread {
        link: kg_domain::Link::Terminal,
        id: ThreadId(id.into()),
        project_id: project,
        environment_id: None,
        title: id.into(),
        title_locked: false,
        provider: "sh".into(),
        status: ThreadStatus::Idle,
        visibility: Visibility::Visible,
        parent_thread_id: None,
        quiet: false,
        notify: kg_domain::ThreadNotify::Default,
        lifecycle_owner_thread_id: None,
        section_id: None,
        pinned: false,
        last_read_at: None,
        latest_attention_at: Timestamp(1),
        mark: kg_domain::ThreadMark::None,
        archived_at: None,
        created_at: Timestamp(1),
        updated_at: Timestamp(1),
    }
}

pub(crate) fn wait_saved(dir: &Path, id: &ThreadId, cx: &mut TestAppContext) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(8);
    loop {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(50));
        cx.run_until_parked();
        if let Ok(store) = kg_store::Store::open(dir.join("kagan.sqlite3"))
            && store.screens().is_ok_and(|rows| {
                rows.iter()
                    .any(|row| &row.thread_id == id && row.screen_kept)
            })
            && store
                .screen_replay(id)
                .is_ok_and(|replay| replay.is_some_and(|replay| !replay.is_empty()))
        {
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the settled screen was not saved"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}
