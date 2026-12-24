use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui::TestAppContext;
use kg_core::Workspace;
use kg_domain::{Op, OpError, OpResult, OutdatedPlugin, Plugin, PluginId, PluginOp, UpdateTarget};
use serde_json::json;

use super::preview::within;
use super::{
    ID, answer, call, check_plugin, git, install, installed_at, open, open_kept, plugin_dir,
    plugin_op, plugin_update, read_manifest, records, run, sample_manifest, thread, tool_names,
    write_plugin,
};
use crate::manifest::{Grant, OLD_UI_SENTENCE};
use crate::migrate::migrate;
use crate::source::Source;

fn old_ui_manifest() -> serde_json::Value {
    let mut value = sample_manifest();
    value["ui"] = json!({"panels": [
        {"id": "side", "title": "Side", "view": "Side", "placement": "left"}
    ]});
    value
}

const OUTDATED_CASES: [(&str, &str); 6] = [
    ("view", "panel side uses \"view\""),
    ("ui.overlay", "ui.overlay is removed"),
    ("ui.settings", "ui.settings as a view is removed"),
    ("floor", "kagan >=0.26.0 is older than 0.27.0"),
    ("floor exact", "kagan 0.26.0 is older than 0.27.0"),
    ("floor caret", "kagan ^0.26.0 is older than 0.27.0"),
];

// A manifest with only the named old-UI reason, and no view/floor fallback masking it.
fn outdated_case(name: &str) -> serde_json::Value {
    let mut value = sample_manifest();
    match name {
        "view" => {
            value["ui"] = json!({"panels": [
                {"id": "side", "title": "Side", "view": "Side", "placement": "left"}
            ]});
        }
        "ui.overlay" => value["ui"] = json!({"overlay": "Cover"}),
        "ui.settings" => value["ui"] = json!({"settings": "Prefs"}),
        "floor" => value["kagan"] = json!(">=0.26.0"),
        "floor exact" => value["kagan"] = json!("0.26.0"),
        "floor caret" => value["kagan"] = json!("^0.26.0"),
        other => panic!("unknown outdated case {other}"),
    }
    value
}

#[test]
fn each_outdated_reason_is_named_and_refused_by_check() {
    for (name, needle) in OUTDATED_CASES {
        let dir = plugin_dir();
        write_plugin(dir.path(), &outdated_case(name));
        let manifest = read_manifest(dir.path()).unwrap();
        let reasons = manifest.outdated_reasons();
        assert_eq!(
            reasons.len(),
            1,
            "{name}: only its reason applies: {reasons:?}"
        );
        assert!(
            reasons[0].contains(needle),
            "{name}: reason {:?} does not name {needle:?}",
            reasons[0]
        );
        assert!(
            reasons[0].contains(OLD_UI_SENTENCE),
            "{name}: {}",
            reasons[0]
        );
        assert_eq!(
            manifest.outdated().as_deref(),
            Some(OLD_UI_SENTENCE),
            "{name}"
        );
        let error = check_plugin(dir.path()).unwrap_err().to_string();
        assert!(error.contains(needle), "{name}: {error}");
        assert!(error.contains(OLD_UI_SENTENCE), "{name}: {error}");
    }
}

#[gpui::test]
fn each_outdated_reason_marks_its_plugin_outdated(cx: &mut TestAppContext) {
    for (name, _) in OUTDATED_CASES {
        let dir = plugin_dir();
        write_plugin(dir.path(), &outdated_case(name));
        let record = installed_at(dir.path());
        open(cx, &[record]);
        let status = status(cx);
        assert_eq!(
            status.state,
            crate::PluginState::Outdated {
                reason: OLD_UI_SENTENCE.into()
            },
            "{name}"
        );
        let list = super::run(cx, Op::Plugin(PluginOp::List)).unwrap();
        let OpResult::Plugins(list) = list else {
            panic!("list")
        };
        assert_eq!(list[0].state.as_deref(), Some("outdated"), "{name}");
        assert_eq!(list[0].error.as_deref(), Some(OLD_UI_SENTENCE), "{name}");
        let logs = logs(cx);
        assert!(logs.contains(OLD_UI_SENTENCE), "{name}: {logs}");
    }
}

#[gpui::test]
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
    let status = status(cx);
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
    let warnings = super::status_warnings(cx);
    assert!(
        warnings
            .iter()
            .any(|line| line.contains("outdated") && line.contains(OLD_UI_SENTENCE)),
        "{warnings:?}"
    );
    let logs = logs(cx);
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

#[gpui::test]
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

impl WaitErr for kg_core::RuntimeTask<Result<OpResult, OpError>> {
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
    record_with(data, repo, &old_ui_manifest(), tag, commit)
}

fn record_with(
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
    let repo = dunce::canonicalize(repo).unwrap();
    Plugin {
        id: PluginId(ID.into()),
        root,
        source: format!("git:{}@{reference}", repo.display()),
        commit: Some(commit.to_owned()),
        enabled: true,
        approved: serde_json::to_value(Grant::of(&manifest)).unwrap(),
        skills: Vec::new(),
        error: None,
        note: None,
        state: None,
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

#[gpui::test]
fn updating_a_current_tag_pinned_plugin_returns_done_untouched(cx: &mut TestAppContext) {
    let (repo, tagged, _head, manifest) = current_git_repo();
    let data = tempfile::tempdir().unwrap();
    let record = record_with(data.path(), repo.path(), &manifest, "v0.2.0", &tagged);
    update_current_is_done(
        cx,
        data,
        record,
        &tagged,
        "a current tag-pinned plugin returns Done without a card",
        "a current tag-pinned plugin asks for no approval",
    );
}

#[gpui::test]
fn updating_a_current_commit_pinned_plugin_returns_done_untouched(cx: &mut TestAppContext) {
    let (repo, _tagged, head, _manifest) = current_git_repo();
    let data = tempfile::tempdir().unwrap();
    let record = record_with(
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
}

fn sample_manifest_version(version: &str) -> serde_json::Value {
    let mut manifest = sample_manifest();
    manifest["version"] = json!(version);
    manifest
}

#[gpui::test]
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
    let mut newest = sample_manifest();
    newest["version"] = json!("3.0.0");
    git_plugin(repo.path(), &newest);
    git(repo.path(), &["commit", "--quiet", "-m", "newest"]);
    git(repo.path(), &["tag", "v0.3.0"]);

    let data = tempfile::tempdir().unwrap();
    let record = old_record(data.path(), repo.path(), "v0.1.0", &old_commit);
    open_record(cx, data, record);

    let updating = update_one(cx, Some(thread()));
    cx.run_until_parked();
    assert_eq!(
        answer(cx, "approve").title,
        format!("Update Echo to 3.0.0 ({ID})?")
    );
    cx.foreground_executor().block_test(updating).unwrap();
    let [record] = records(cx).try_into().unwrap();
    let repo_path = dunce::canonicalize(repo.path()).unwrap();
    assert_eq!(record.source, format!("git:{}@v0.3.0", repo_path.display()));
    assert_eq!(
        record.commit.as_deref(),
        Some(git(repo.path(), &["rev-parse", "v0.3.0"]).as_str())
    );
    let status = status(cx);
    assert_eq!(status.state, crate::PluginState::Ready);
}

fn old_tag_file(repo: &Path, manifest: &serde_json::Value) {
    write_plugin(&repo.join("echo"), manifest);
}

fn status(cx: &mut TestAppContext) -> crate::PluginStatus {
    cx.update(|cx| {
        crate::PluginHost::global(cx)
            .read(cx)
            .status()
            .into_iter()
            .find(|status| status.id == PluginId(ID.into()))
            .expect("status")
    })
}

fn logs(cx: &mut TestAppContext) -> String {
    cx.update(|cx| {
        let host = crate::PluginHost::global(cx);
        let path = host
            .read(cx)
            .data_dir
            .join("plugins")
            .join(ID)
            .join("logs.jsonl");
        std::fs::read_to_string(path).unwrap_or_default()
    })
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
        within(cx, updating, Duration::from_secs(2)).map(Result::unwrap),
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

#[gpui::test]
fn updating_an_outdated_subfolder_plugin_finds_its_prefixed_tag(cx: &mut TestAppContext) {
    let repo = tempfile::tempdir().unwrap();
    git(repo.path(), &["init", "--quiet", "--initial-branch=main"]);
    git(repo.path(), &["config", "user.email", "test@example.com"]);
    write_plugin(&repo.path().join("echo"), &old_ui_manifest());
    git(repo.path(), &["add", "."]);
    git(repo.path(), &["commit", "--quiet", "-m", "old"]);
    git(repo.path(), &["tag", "echo/v0.1.0"]);
    let old_commit = git(repo.path(), &["rev-parse", "HEAD"]);
    let mut newer = sample_manifest();
    newer["version"] = json!("2.0.0");
    git_plugin(repo.path(), &newer);
    git(repo.path(), &["commit", "--quiet", "-m", "new"]);
    git(repo.path(), &["tag", "echo/v0.2.0"]);

    let data = tempfile::tempdir().unwrap();
    let record = old_record(data.path(), repo.path(), "echo/v0.1.0", &old_commit);
    open_record(cx, data, record);

    let updating = update_one(cx, Some(thread()));
    cx.run_until_parked();
    assert_eq!(
        answer(cx, "approve").title,
        format!("Update Echo to 2.0.0 ({ID})?")
    );
    cx.foreground_executor().block_test(updating).unwrap();
    let [record] = records(cx).try_into().unwrap();
    let repo_path = dunce::canonicalize(repo.path()).unwrap();
    assert_eq!(
        record.source,
        format!("git:{}@echo/v0.2.0", repo_path.display())
    );
    assert_eq!(
        record.commit.as_deref(),
        Some(git(repo.path(), &["rev-parse", "echo/v0.2.0"]).as_str())
    );
}

#[gpui::test]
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
    open_record(cx, data, record);

    let error = update_one(cx, Some(thread())).wait_err(cx);
    assert_eq!(error, "no version for kagan 0.27 yet");
    let list = super::run(cx, Op::Plugin(PluginOp::List)).unwrap();
    let OpResult::Plugins(list) = list else {
        panic!("list")
    };
    assert_eq!(list[0].state.as_deref(), Some("outdated"));
    assert_eq!(list[0].error.as_deref(), Some(OLD_UI_SENTENCE));
}

#[gpui::test]
fn updating_an_outdated_plugin_from_a_folder_with_old_ui_is_refused(cx: &mut TestAppContext) {
    let dir = plugin_dir();
    write_plugin(dir.path(), &old_ui_manifest());
    open(cx, &[installed_at(dir.path())]);
    let updating = update_one(cx, None);
    let error = updating.wait_err(cx);
    assert!(error.contains(OLD_UI_SENTENCE), "{error}");
}

#[test]
fn retired_standalone_sources_rewrite_to_the_plugins_monorepo() {
    for slug in [
        "acp-registry",
        "auto-name",
        "canvas",
        "kanban",
        "timeline",
        "vscodium",
    ] {
        for base in [
            format!("https://github.com/kagan-sh/{slug}"),
            format!("https://github.com/kagan-sh/{slug}/"),
            format!("https://github.com/kagan-sh/{slug}.git"),
            format!("https://github.com/kagan-sh/{slug}.git/"),
            format!("ssh://git@github.com/kagan-sh/{slug}"),
            format!("ssh://git@github.com/kagan-sh/{slug}.git"),
            format!("git@github.com:kagan-sh/{slug}"),
            format!("git@github.com:kagan-sh/{slug}.git"),
        ] {
            for reference in ["main", "v0.1.0", "0123456789abcdef0123456789abcdef01234567"] {
                let text = format!("git:{base}@{reference}");
                let source = Source::parse(&text).unwrap();
                let (source, subfolder) = migrate(&source).unwrap_or_else(|| panic!("{text}"));
                let Source::Git { url, reference } = source else {
                    panic!("{text} is not git")
                };
                assert_eq!(url, "https://github.com/kagan-sh/plugins", "{text}");
                assert_eq!(reference, "main", "{text}");
                assert_eq!(
                    format!("git:{url}@{reference}"),
                    "git:https://github.com/kagan-sh/plugins@main",
                    "{text}"
                );
                assert_eq!(subfolder, Path::new("plugins").join(slug), "{text}");
            }
        }
    }
}

#[test]
fn other_git_sources_are_not_rewritten() {
    for url in [
        "https://github.com/kagan-sh/plugins",
        "https://github.com/kagan-sh/plugins/tree/main/plugins/canvas",
        "https://github.com/kagan-sh/browser-automation",
        "https://github.com/kagan-sh/canvas-extra",
        "https://github.com/acme/canvas",
        "https://gitlab.com/kagan-sh/canvas",
        "git@github.com:kagan-sh/kagan",
        "ssh://git@github.com/kagan-sh/plugins",
    ] {
        let text = format!("git:{url}@main");
        let source = Source::parse(&text).unwrap();
        assert!(migrate(&source).is_none(), "{text}");
    }
    let local = Source::parse("/tmp/canvas").unwrap();
    assert!(migrate(&local).is_none());
}

struct Retired {
    _repo: tempfile::TempDir,
    data: tempfile::TempDir,
    _personas: tempfile::TempDir,
    data_path: PathBuf,
    plugins: PathBuf,
    record: Plugin,
    old_commit: String,
    new_commit: String,
    monorepo: String,
    personas_path: PathBuf,
}

fn retired_manifest(version: &str) -> serde_json::Value {
    let mut manifest = sample_manifest();
    manifest["version"] = json!(version);
    manifest["settings"]["personasDir"] = json!({"type": "folder", "title": "Personas"});
    manifest
}

fn retired_fixture(enabled: bool) -> Retired {
    let repo = tempfile::tempdir().unwrap();
    git(repo.path(), &["init", "--quiet", "--initial-branch=main"]);
    write_plugin(
        &repo.path().join("plugins/kanban"),
        &retired_manifest("2.0.0"),
    );
    git(repo.path(), &["add", "."]);
    git(repo.path(), &["commit", "--quiet", "-m", "monorepo"]);
    let new_commit = git(repo.path(), &["rev-parse", "HEAD"]);
    let monorepo = dunce::canonicalize(repo.path())
        .unwrap()
        .display()
        .to_string();

    let data = tempfile::tempdir().unwrap();
    let data_path = dunce::canonicalize(data.path()).unwrap();
    let plugins = kg_core::plugins_dir(&data_path);
    let old_commit = "1111111111111111111111111111111111111111".to_owned();
    let id = PluginId(ID.into());
    let root = crate::source::checkout(&plugins, &id, &old_commit);
    write_plugin(&root, &retired_manifest("1.0.0"));
    let manifest = crate::manifest::read(&root, &data_path).unwrap();
    let personas = tempfile::tempdir().unwrap();
    let personas_path = dunce::canonicalize(personas.path()).unwrap();
    let mut grant = Grant::of(&manifest);
    grant
        .paths
        .insert("personasDir".into(), personas_path.clone());
    let record = Plugin {
        id,
        root,
        source: "git:https://github.com/kagan-sh/kanban@v0.1.0".into(),
        commit: Some(old_commit.clone()),
        enabled,
        approved: serde_json::to_value(&grant).unwrap(),
        skills: Vec::new(),
        error: None,
        note: None,
        state: None,
    };
    Retired {
        _repo: repo,
        data,
        _personas: personas,
        data_path,
        plugins,
        record,
        old_commit,
        new_commit,
        monorepo,
        personas_path,
    }
}

#[gpui::test]
fn a_retired_standalone_plugin_updates_from_the_monorepo(cx: &mut TestAppContext) {
    let Retired {
        _repo,
        data,
        _personas,
        data_path,
        plugins,
        record,
        old_commit,
        new_commit,
        monorepo,
        personas_path,
    } = retired_fixture(true);
    let _target = crate::migrate::set_monorepo(&monorepo);
    open_kept(cx, &data_path, data, &[record]);

    let OpResult::Outdated {
        plugins: behind,
        failed,
    } = run(cx, Op::Plugin(PluginOp::Outdated)).unwrap()
    else {
        panic!("outdated")
    };
    assert!(failed.is_empty(), "{failed:?}");
    assert_eq!(
        behind,
        vec![OutdatedPlugin {
            id: PluginId(ID.into()),
            name: "Echo".into(),
            current: old_commit,
            latest: new_commit.clone(),
        }]
    );

    assert_eq!(
        run(
            cx,
            Op::Plugin(plugin_update(UpdateTarget::One(PluginId(ID.into())), None))
        )
        .unwrap(),
        OpResult::Done
    );
    let [record] = records(cx).try_into().unwrap();
    assert_eq!(record.source, format!("git:{monorepo}@main"));
    assert_eq!(record.commit.as_deref(), Some(new_commit.as_str()));
    assert_eq!(
        record.root,
        crate::source::checkout(&plugins, &PluginId(ID.into()), &new_commit).join("plugins/kanban")
    );
    assert!(record.enabled);
    let approved: Grant = serde_json::from_value(record.approved).unwrap();
    assert_eq!(approved.paths.get("personasDir"), Some(&personas_path));
    assert_eq!(status(cx).state, crate::PluginState::Ready);
    assert_eq!(
        call(cx, "echo", json!({ "text": "hi" })).unwrap(),
        OpResult::ToolReply {
            text: format!("{ID} hi true"),
            is_error: false
        }
    );
}

#[gpui::test]
fn update_all_migrates_a_retired_plugin_and_keeps_its_folder_paths(cx: &mut TestAppContext) {
    let Retired {
        _repo,
        data,
        _personas,
        data_path,
        plugins,
        record,
        new_commit,
        monorepo,
        personas_path,
        ..
    } = retired_fixture(false);
    let _target = crate::migrate::set_monorepo(&monorepo);
    open_kept(cx, &data_path, data, &[record]);

    assert_eq!(
        run(cx, Op::Plugin(plugin_update(UpdateTarget::All, None))).unwrap(),
        OpResult::Updated {
            updated: vec![PluginId(ID.into())],
            failed: vec![],
            needs_approval: vec![],
        }
    );
    let [record] = records(cx).try_into().unwrap();
    assert_eq!(record.source, format!("git:{monorepo}@main"));
    assert_eq!(
        record.root,
        crate::source::checkout(&plugins, &PluginId(ID.into()), &new_commit).join("plugins/kanban")
    );
    assert!(!record.enabled);
    let approved: Grant = serde_json::from_value(record.approved).unwrap();
    assert_eq!(approved.paths.get("personasDir"), Some(&personas_path));
}

#[gpui::test]
fn reload_refuses_a_git_installed_plugin(cx: &mut TestAppContext) {
    let (repo, tagged, _head, manifest) = current_git_repo();
    let data = tempfile::tempdir().unwrap();
    let record = record_with(data.path(), repo.path(), &manifest, "v0.2.0", &tagged);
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
}
