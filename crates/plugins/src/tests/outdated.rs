use std::path::Path;
use std::time::Duration;

use super::TestContext as TestAppContext;
use kg_core::Workspace;
use kg_domain::{OpError, OpResult, Plugin, PluginId, PluginOp, UpdateTarget};
use serde_json::json;

use super::{
    ID, git, git_url, open_kept, plugin_op, records, sample_manifest, thread, write_plugin,
};
use crate::manifest::Grant;

fn git_plugin(repo: &Path, manifest: &serde_json::Value) {
    let root = repo.join("echo");
    write_plugin(&root, manifest);
    git(repo, &["add", "."]);
}

fn git_record(
    data: &Path,
    repo: &Path,
    manifest: &serde_json::Value,
    reference: &str,
    commit: &str,
) -> Plugin {
    let data = dunce::canonicalize(data).unwrap();
    let plugins = kg_core::plugins_dir(&data);
    let root = crate::source::checkout(&plugins, &PluginId(ID.into()), commit).join("echo");
    write_plugin(&root, manifest);
    let manifest = crate::manifest::read(&root, &data).unwrap();
    Plugin {
        id: PluginId(ID.into()),
        root,
        source: format!("git:{}@{reference}", git_url(repo)),
        commit: Some(commit.to_owned()),
        enabled: true,
        approved: serde_json::to_value(Grant::of(&manifest)).unwrap(),
        skills: Vec::new(),
        error: None,
        note: None,
    }
}

fn current_git_repo() -> (tempfile::TempDir, String, String, serde_json::Value) {
    let repo = tempfile::tempdir().unwrap();
    git(repo.path(), &["init", "--quiet", "--initial-branch=main"]);
    git(repo.path(), &["config", "user.email", "test@example.com"]);
    let mut manifest = sample_manifest();
    manifest["version"] = json!("2.0.0");
    git_plugin(repo.path(), &manifest);
    git(repo.path(), &["commit", "--quiet", "-m", "v2"]);
    git(repo.path(), &["tag", "v0.2.0"]);
    let tagged = git(repo.path(), &["rev-parse", "HEAD"]);
    let mut newer = sample_manifest();
    newer["version"] = json!("3.0.0");
    git_plugin(repo.path(), &newer);
    git(repo.path(), &["commit", "--quiet", "-m", "v3"]);
    git(repo.path(), &["tag", "v0.3.0"]);
    let head = git(repo.path(), &["rev-parse", "HEAD"]);
    (repo, tagged, head, manifest)
}

#[test]
fn updating_a_current_tag_pinned_plugin_returns_done_untouched() {
    TestAppContext::run(|cx| {
        let (repo, tagged, _head, manifest) = current_git_repo();
        let data = tempfile::tempdir().unwrap();
        let record = git_record(data.path(), repo.path(), &manifest, "v0.2.0", &tagged);
        update_current_is_done(
            cx,
            data,
            record,
            &tagged,
            "a current tag-pinned plugin returns Done without a card",
            "a current tag-pinned plugin asks for no approval",
        );
    });
}

#[test]
fn updating_a_current_commit_pinned_plugin_returns_done_untouched() {
    TestAppContext::run(|cx| {
        let (repo, _tagged, head, _manifest) = current_git_repo();
        let data = tempfile::tempdir().unwrap();
        let record = git_record(
            data.path(),
            repo.path(),
            &sample_manifest_version("3.0.0"),
            &head,
            &head,
        );
        update_current_is_done(
            cx,
            data,
            record,
            &head,
            "a current commit-pinned plugin returns Done without a card",
            "a current commit-pinned plugin asks for no approval",
        );
    });
}

fn sample_manifest_version(version: &str) -> serde_json::Value {
    let mut manifest = sample_manifest();
    manifest["version"] = json!(version);
    manifest
}

fn open_record(cx: &mut TestAppContext, data: tempfile::TempDir, record: Plugin) {
    let path = data.path().to_path_buf();
    open_kept(cx, &path, data, &[record]);
}

fn update_one(
    cx: &mut TestAppContext,
    thread_id: Option<kg_domain::ThreadId>,
) -> kg_core::RuntimeTask<Result<OpResult, OpError>> {
    plugin_op(
        cx,
        PluginOp::Update {
            target: UpdateTarget::One(PluginId(ID.into())),
            thread_id,
        },
    )
}

fn update_current_is_done(
    cx: &mut TestAppContext,
    data: tempfile::TempDir,
    record: Plugin,
    commit: &str,
    done: &str,
    quiet: &str,
) {
    let source = record.source.clone();
    open_record(cx, data, record);
    let updating = update_one(cx, Some(thread()));
    assert_eq!(
        within(cx, updating, Duration::from_secs(2)).map(|task| task.unwrap()),
        Some(OpResult::Done),
        "{done}"
    );
    assert_eq!(
        cx.update(|cx| Workspace::global(cx).read(cx).approvals().count()),
        0,
        "{quiet}"
    );
    let [record] = records(cx).try_into().unwrap();
    assert_eq!(record.source, source);
    assert_eq!(record.commit.as_deref(), Some(commit));
}

fn within<T: Unpin + 'static>(
    cx: &mut TestAppContext,
    task: impl std::future::Future<Output = T> + 'static,
    wait: Duration,
) -> Option<T> {
    let timeout = cx.executor().timer(wait);
    cx.foreground_executor().block_test(async move {
        match futures::future::select(Box::pin(task), Box::pin(timeout)).await {
            futures::future::Either::Left((value, _)) => Some(value),
            futures::future::Either::Right(_) => None,
        }
    })
}

trait WaitErr {
    fn wait_err(self, cx: &mut TestAppContext) -> String;
}

impl WaitErr for kg_core::RuntimeTask<Result<OpResult, OpError>> {
    fn wait_err(self, cx: &mut TestAppContext) -> String {
        cx.run_until_parked();
        cx.foreground_executor()
            .block_test(self)
            .expect_err("the operation must fail")
            .to_string()
    }
}

#[test]
fn reload_refuses_a_git_installed_plugin() {
    TestAppContext::run(|cx| {
        let (repo, tagged, _head, manifest) = current_git_repo();
        let data = tempfile::tempdir().unwrap();
        let record = git_record(data.path(), repo.path(), &manifest, "v0.2.0", &tagged);
        open_record(cx, data, record);
        let error = plugin_op(
            cx,
            PluginOp::Reload {
                id: PluginId(ID.into()),
                thread_id: None,
            },
        )
        .wait_err(cx);
        assert!(error.contains("installed from git"), "{error}");
    });
}
