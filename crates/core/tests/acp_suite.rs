#![expect(
    clippy::disallowed_types,
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "integration tests spawn fake agents and stop at the first broken step"
)]

pub(crate) const FAKE_AGENT_TEST: &str = "acp::fake_agent";

#[expect(
    clippy::single_component_path_imports,
    reason = "common/*.rs resolves super::kg_core in both unit and integration tests"
)]
pub(crate) use kg_core;
use kg_core::Workspace;
use kg_core::test_support::TestAppContext;

mod tests {
    pub(crate) use kg_core::test_support;
}

#[path = "common/acp.rs"]
mod acp_common;
#[path = "common/acp_extras.rs"]
mod acp_extras;
#[path = "common/acp_shared.rs"]
mod acp_shared;
mod common;
#[path = "common/process.rs"]
mod process_common;
#[cfg(unix)]
#[path = "common/screen.rs"]
mod screen_common;
#[path = "common/suite.rs"]
mod suite_common;

use std::path::Path;

use acp_extras::{busy_of, expect_threads, read_json, worktree_run};
#[cfg(unix)]
use acp_shared::sent_text;
use acp_shared::{
    agent_said, alive, answer_approve, approve_pending, archive, ask_options,
    assert_quit_leaves_the_turn, dispatch_delete, drive, empty_repo, ended, environment_of, events,
    expect_project, finish_quit, first_approval, gone, kinds_of, pending, pending_delete,
    personal_run, stop, stop_and_wait, thread_list, unarchive, wait_for, wake_shown,
};
use common::{Fixture, Result, expect_thread, op, open_at, program, thread, wait_for_status};
use kg_domain::*;
#[cfg(unix)]
use process_common::script;
use process_common::{pid_of, started};
#[cfg(unix)]
use screen_common::screen_with;
use suite_common::diff_paths;

#[path = "acp/acp.rs"]
mod acp;
#[path = "acp/saved_prompt.rs"]
mod saved_prompt;
#[path = "acp/thread.rs"]
mod thread_tests;

async fn socket_rename(id: &ThreadId, title: &str, cx: &mut TestAppContext) -> Result<OpResult> {
    let id = id.clone();
    let title = title.to_owned();
    cx.update(|cx| Workspace::rename_once(id, title, cx)).await
}

async fn environment_branch(id: &EnvironmentId, cx: &mut TestAppContext) -> Option<String> {
    let OpResult::Environment(folder) =
        op(Op::Environment(EnvironmentOp::Get { id: id.clone() }), cx)
            .await
            .unwrap()
    else {
        panic!("environment")
    };
    folder.branch
}

fn plant_old_turn(db: &Path, id: &ThreadId) {
    let mut store = kg_store::Store::open(db).unwrap();
    store
        .set_thread_status(id, ThreadStatus::Active, Timestamp(1))
        .unwrap();
    store
        .append_events(
            id,
            Timestamp(1),
            [
                EventKind::Message {
                    role: Role::Agent,
                    text: "still here".into(),
                    message_id: None,
                    origin: None,
                    attachments: Vec::new(),
                },
                EventKind::Tool(ToolCall {
                    id: "tool-1".into(),
                    name: Some("read".into()),
                    kind: None,
                    title: None,
                    status: Some(ToolStatus::Completed),
                    input: None,
                    output: None,
                    diff: Vec::new(),
                    locations: Vec::new(),
                    approval: None,
                }),
            ],
        )
        .unwrap();
    store
        .put_pending_interaction(&PendingInteraction {
            id: PendingInteractionId("ask".into()),
            thread_id: id.clone(),
            title: "Allow".into(),
            options: vec![InteractionOption {
                id: "allow".into(),
                label: "Allow".into(),
                description: None,
                role: None,
            }],
            fields: None,
            detail: None,
            other: false,
            created_at: Timestamp(1),
        })
        .unwrap();
}
