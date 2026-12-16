use std::path::Path;

use gpui_kit::TestAppContext;
use kg_domain::{Op, OpError, OpResult, Plugin, PluginId, PluginOp, UpdateTarget};
use serde_json::json;

use super::{
    ID, answer, call, git, install, installed_at, open, open_kept, plugin_dir, plugin_op, records,
    sample_manifest, thread, tool_names, write_plugin,
};
use crate::manifest::{Grant, OLD_UI_SENTENCE};

fn old_ui_manifest() -> serde_json::Value {
    let mut value = sample_manifest();
    value["ui"] = json!({"panels": [
        {"id": "side", "title": "Side", "view": "Side", "placement": "left"}
    ]});
    value
}

#[gpui_kit::test]
fn an_outdated_plugin_stays_installed_without_contributions(cx: &mut TestAppContext) {
    let dir = plugin_dir();
    write_plugin(dir.path(), &old_ui_manifest());
    std::fs::create_dir_all(dir.path().join("skills/my-skill")).unwrap();
    std::fs::write(
        dir.path().join("skills/my-skill/SKILL.md"),
        "---\nname: my-skill\ndescription: Mine\n---\nInstructions",
    )
    .unwrap();
    let mut manifest_data = old_ui_manifest();
    manifest_data["kagan"] = json!(">=0.26.0");
    manifest_data["skills"] = json!(["skills/my-skill"]);
    manifest_data["ui"]["status"] = json!({"title": "Side"});
    manifest_data["commands"] = json!([
        {"id": "go", "title": "Go", "when": "always"}
    ]);
    manifest_data["schedules"] = json!([{"id": "tick", "every": 1}]);
    write_plugin(dir.path(), &manifest_data);
    let record = installed_at(dir.path());
    open(cx, &[record]);

    assert!(!super::loaded(cx));
    let (_, tools) = tool_names(cx);
    assert_eq!(tools, ["skill_load"], "no tool from an outdated plugin");
    assert!(
        cx.update(|cx| crate::contributions(cx).unwrap().is_empty()),
        "no panel or status contribution"
    );
    let status = cx.update(|cx| {
        crate::PluginHost::global(cx)
            .read(cx)
            .status()
            .into_iter()
            .find(|status| status.id == PluginId(ID.into()))
            .expect("status")
    });
    assert_eq!(
        status.state,
        crate::PluginState::Outdated {
            reason: OLD_UI_SENTENCE.into()
        }
    );
    let list = super::run(cx, Op::Plugin(PluginOp::List)).unwrap();
    let OpResult::Plugins(list) = list else {
        panic!("list")
    };
    assert_eq!(list[0].state.as_deref(), Some("outdated"));
    assert_eq!(list[0].error.as_deref(), Some(OLD_UI_SENTENCE));
    let status = super::run(
        cx,
        Op::Status {
            thread_id: None,
            project_id: None,
            environment_id: None,
        },
    )
    .unwrap();
    let OpResult::Status { warnings, .. } = status else {
        panic!("status")
    };
    assert!(
        warnings
            .iter()
            .any(|line| line.contains("outdated") && line.contains(OLD_UI_SENTENCE)),
        "{warnings:?}"
    );
    let logs = cx.update(|cx| {
        let host = crate::PluginHost::global(cx);
        let path = host
            .read(cx)
            .data_dir
            .join("plugins")
            .join(ID)
            .join("logs.jsonl");
        std::fs::read_to_string(path).unwrap_or_default()
    });
    assert!(logs.contains(OLD_UI_SENTENCE), "{logs}");
    assert!(
        !super::loaded(cx),
        "the script never ran for an outdated plugin"
    );
    assert!(matches!(
        call(cx, "echo", json!({"text": "hi"})),
        Err(OpError::NotFound(_))
    ));
}

#[gpui_kit::test]
fn installing_an_old_ui_plugin_is_refused_with_the_sentence(cx: &mut TestAppContext) {
    let dir = plugin_dir();
    write_plugin(dir.path(), &old_ui_manifest());
    open(cx, &[]);
    let error = plugin_op(cx, install(dir.path().display().to_string(), None, None)).wait_err(cx);
    assert!(error.contains(OLD_UI_SENTENCE), "{error}");
    assert!(records(cx).is_empty());

    let low = plugin_dir();
    let mut manifest = sample_manifest();
    manifest["kagan"] = json!(">=0.26.0");
    write_plugin(low.path(), &manifest);
    let error = plugin_op(cx, install(low.path().display().to_string(), None, None)).wait_err(cx);
    assert!(error.contains(OLD_UI_SENTENCE), "{error}");
}

trait WaitErr {
    fn wait_err(self, cx: &mut TestAppContext) -> String;
}

impl WaitErr for gpui_kit::Task<Result<OpResult, OpError>> {
    fn wait_err(self, cx: &mut TestAppContext) -> String {
        cx.run_until_parked();
        cx.foreground_executor()
            .block_test(self)
            .expect_err("the operation must fail")
            .to_string()
    }
}

fn git_plugin(repo: &Path, manifest: &serde_json::Value) {
    let root = repo.join("echo");
    write_plugin(&root, manifest);
    git(repo, &["add", "."]);
}

fn old_record(data: &Path, repo: &Path, tag: &str, commit: &str) -> Plugin {
    let data = dunce::canonicalize(data).unwrap();
    let plugins = kg_core::plugins_dir(&data);
    let root = crate::source::checkout(&plugins, &PluginId(ID.into()), commit).join("echo");
    write_plugin(&root, &old_ui_manifest());
    let manifest = crate::manifest::read(&root, &data).unwrap();
    let repo = dunce::canonicalize(repo).unwrap();
    Plugin {
        id: PluginId(ID.into()),
        root,
        source: format!("git:{}@{tag}", repo.display()),
        commit: Some(commit.to_owned()),
        enabled: true,
        approved: serde_json::to_value(Grant::of(&manifest, &repo)).unwrap(),
        skills: Vec::new(),
        error: None,
        state: None,
    }
}

#[gpui_kit::test]
fn updating_an_outdated_git_plugin_finds_the_newest_matching_tag(cx: &mut TestAppContext) {
    let repo = tempfile::tempdir().unwrap();
    git(repo.path(), &["init", "--quiet", "--initial-branch=main"]);
    git(repo.path(), &["config", "user.email", "test@example.com"]);
    let old = old_ui_manifest();
    old_tag_file(repo.path(), &old);
    git(repo.path(), &["add", "."]);
    git(repo.path(), &["commit", "--quiet", "-m", "old"]);
    git(repo.path(), &["tag", "v0.1.0"]);
    let old_commit = git(repo.path(), &["rev-parse", "HEAD"]);
    let mut newer = sample_manifest();
    newer["version"] = json!("2.0.0");
    git_plugin(repo.path(), &newer);
    git(repo.path(), &["commit", "--quiet", "-m", "new"]);
    git(repo.path(), &["tag", "v0.2.0"]);

    let data = tempfile::tempdir().unwrap();
    let record = old_record(data.path(), repo.path(), "v0.1.0", &old_commit);
    let path = data.path().to_path_buf();
    open_kept(cx, &path, data, &[record]);

    let updating = plugin_op(
        cx,
        PluginOp::Update {
            target: UpdateTarget::One(PluginId(ID.into())),
            thread_id: Some(thread()),
        },
    );
    cx.run_until_parked();
    assert_eq!(
        answer(cx, "approve").title,
        format!("Update Echo to 2.0.0 ({ID})?")
    );
    cx.foreground_executor().block_test(updating).unwrap();
    let [record] = records(cx).try_into().unwrap();
    let repo_path = dunce::canonicalize(repo.path()).unwrap();
    assert_eq!(record.source, format!("git:{}@v0.2.0", repo_path.display()));
    assert_eq!(
        record.commit.as_deref(),
        Some(git(repo.path(), &["rev-parse", "v0.2.0"]).as_str())
    );
    let status = cx.update(|cx| {
        crate::PluginHost::global(cx)
            .read(cx)
            .status()
            .into_iter()
            .find(|status| status.id == PluginId(ID.into()))
            .unwrap()
    });
    assert_eq!(status.state, crate::PluginState::Ready);
}

fn old_tag_file(repo: &Path, manifest: &serde_json::Value) {
    write_plugin(&repo.join("echo"), manifest);
}

#[gpui_kit::test]
fn an_outdated_plugin_with_no_matching_tag_says_there_is_no_version_yet(cx: &mut TestAppContext) {
    let repo = tempfile::tempdir().unwrap();
    git(repo.path(), &["init", "--quiet", "--initial-branch=main"]);
    let old = old_ui_manifest();
    write_plugin(&repo.path().join("echo"), &old);
    git(repo.path(), &["add", "."]);
    git(repo.path(), &["commit", "--quiet", "-m", "old"]);
    git(repo.path(), &["tag", "v0.1.0"]);
    let old_commit = git(repo.path(), &["rev-parse", "HEAD"]);

    let data = tempfile::tempdir().unwrap();
    let record = old_record(data.path(), repo.path(), "v0.1.0", &old_commit);
    let path = data.path().to_path_buf();
    open_kept(cx, &path, data, &[record]);

    let error = plugin_op(
        cx,
        PluginOp::Update {
            target: UpdateTarget::One(PluginId(ID.into())),
            thread_id: Some(thread()),
        },
    )
    .wait_err(cx);
    assert_eq!(error, "no version for kagan 0.27 yet");
    let list = super::run(cx, Op::Plugin(PluginOp::List)).unwrap();
    let OpResult::Plugins(list) = list else {
        panic!("list")
    };
    assert_eq!(list[0].state.as_deref(), Some("outdated"));
    assert_eq!(list[0].error.as_deref(), Some(OLD_UI_SENTENCE));
}

#[gpui_kit::test]
fn updating_an_outdated_plugin_from_a_folder_with_old_ui_is_refused(cx: &mut TestAppContext) {
    let dir = plugin_dir();
    write_plugin(dir.path(), &old_ui_manifest());
    open(cx, &[installed_at(dir.path())]);
    let updating = plugin_op(
        cx,
        PluginOp::Update {
            target: UpdateTarget::One(PluginId(ID.into())),
            thread_id: None,
        },
    );
    let error = updating.wait_err(cx);
    assert!(error.contains(OLD_UI_SENTENCE), "{error}");
}
