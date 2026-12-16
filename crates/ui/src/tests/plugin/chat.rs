use std::path::Path;

use kg_domain::{Thread, ThreadId, ThreadStatus, Timestamp, Visibility};

pub(super) const CHAT: &str = "thr_chat";
pub(super) const SHELL: &str = "thr_shell";
const OTHER: &str = "thr_other";

pub(super) fn seed(path: &Path) {
    let mut store = kg_store::Store::open(path.join("kagan.sqlite3")).unwrap();
    let record = |id: &str, link| Thread {
        id: ThreadId(id.into()),
        project_id: kg_domain::ProjectId("prj_kagan".into()),
        environment_id: None,
        title: id.into(),
        title_locked: false,
        provider: "opencode".into(),
        link,
        status: ThreadStatus::Idle,
        visibility: Visibility::Visible,
        parent_thread_id: None,
        quiet: false,
        notify: kg_domain::ThreadNotify::Default,
        lifecycle_owner_thread_id: None,
        section_id: None,
        pinned: false,
        last_read_at: None,
        latest_attention_at: Timestamp(0),
        mark: kg_domain::ThreadMark::None,
        archived_at: None,
        created_at: Timestamp(0),
        updated_at: Timestamp(0),
    };
    store
        .put_environment(&kg_domain::Environment {
            id: kg_domain::EnvironmentId("env_chat".into()),
            project_id: kg_domain::ProjectId("prj_kagan".into()),
            path: path.join("worktree"),
            status: kg_domain::EnvironmentStatus::Ready,
            provider: kg_domain::EnvironmentProvider::Worktree,
            branch: None,
            base_branch: None,
            retire_at: None,
            error: None,
        })
        .unwrap();
    let chat = Thread {
        environment_id: Some(kg_domain::EnvironmentId("env_chat".into())),
        ..record(CHAT, kg_domain::Link::Acp)
    };
    store.put_thread(&chat).unwrap();
    store
        .put_thread(&record(SHELL, kg_domain::Link::Terminal))
        .unwrap();
    store
        .put_thread(&record(OTHER, kg_domain::Link::Acp))
        .unwrap();
    store
        .append_events(
            &ThreadId(CHAT.into()),
            Timestamp(1),
            [kg_domain::EventKind::Message {
                role: kg_domain::Role::Agent,
                text: "hi there".into(),
                message_id: None,
                attachments: Vec::new(),
            }],
        )
        .unwrap();
}
