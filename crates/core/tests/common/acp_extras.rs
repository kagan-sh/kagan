use std::path::Path;

use super::common::{Fixture, op, op_value, program};
use super::kg_core::test_support::TestAppContext;
use kg_domain::*;
use serde_json::{Value, json};

impl super::acp_common::Agent {
    // What the agent answers `session/new` or `session/load` with, besides the session id.
    pub(crate) fn answering(&self, which: &str, answer: &Value) {
        std::fs::write(
            self.path(&format!("answer-{which}.json")),
            answer.to_string(),
        )
        .unwrap();
    }
}

pub(crate) async fn expect_threads(operation: Op, cx: &mut TestAppContext) -> Vec<Thread> {
    let OpResult::Threads(threads) = op_value(operation, cx).await else {
        panic!("threads")
    };
    threads
}

// The fake agent writes a file with `fs::write`, which truncates before it writes, so a read that
// starts on `exists()` can see an empty file. Wait until the file holds a JSON value instead.
pub(crate) fn read_json(path: &Path, cx: &mut TestAppContext) -> Value {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        cx.run_until_parked();
        if let Ok(text) = std::fs::read_to_string(path)
            && let Ok(value) = serde_json::from_str(&text)
        {
            return value;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "{} never held a JSON value",
            path.display()
        );
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(20));
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

pub(crate) fn busy_of(fixture: &Fixture, id: &ThreadId, cx: &mut TestAppContext) -> bool {
    cx.read(|cx| {
        fixture
            .workspace
            .read(cx)
            .thread(id)
            .unwrap()
            .read(cx)
            .busy()
    })
}

pub(crate) fn worktree_run(fixture: &Fixture, title: Option<&str>, base: Option<&str>) -> Op {
    Op::Thread(ThreadOp::Run(Box::new(Run {
        title: title.map(str::to_owned),
        environment: EnvironmentSpec::Worktree {
            base_branch: base.map(str::to_owned),
            branch: None,
        },
        ..fixture.run_thread(program())
    })))
}

pub(crate) async fn steer_text(id: &ThreadId, text: &str, cx: &mut TestAppContext) -> OpResult {
    op(
        Op::Thread(ThreadOp::Steer {
            id: id.clone(),
            text: Some(text.into()),
            message: None,
            attachments: Vec::new(),
        }),
        cx,
    )
    .await
    .unwrap()
}

pub(crate) fn model_choice(current: &str) -> Value {
    json!({
        "configOptions": [{
            "id": "model",
            "name": "Model",
            "category": "model",
            "type": "select",
            "currentValue": current,
            "options": [
                {"value": "sonnet", "name": "Sonnet 5.5"},
                {"value": "opus", "name": "Opus 5.5"},
            ],
        }],
    })
}
