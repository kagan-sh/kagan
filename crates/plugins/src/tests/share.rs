use std::path::Path;

use super::TestContext as TestAppContext;
use kg_domain::{Op, OpError, OpResult, PluginOp};
use serde_json::json;

use super::{
    ID, answer, git, git_url, install, open, plugin_op, records, run, sample_manifest, thread,
    write_plugin,
};

#[test]
fn share_refuses_a_plugin_that_is_not_in_a_git_repository() {
    TestAppContext::run(|cx| {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("echo");
        write_plugin(&folder, &sample_manifest());
        open(cx, &[]);
        let error = run(
            cx,
            Op::Plugin(PluginOp::Share {
                path: folder.as_path().into(),
            }),
        )
        .unwrap_err();
        assert_eq!(
            error,
            OpError::Invalid(format!("{} is not in a git repository", folder.display()))
        );
        let repo = dir.path().join("repo");
        std::fs::create_dir(&repo).unwrap();
        git(&repo, &["init", "-q"]);
        let inside_git = repo.join(".git").join("echo");
        write_plugin(&inside_git, &sample_manifest());
        let error = run(
            cx,
            Op::Plugin(PluginOp::Share {
                path: inside_git.as_path().into(),
            }),
        )
        .unwrap_err();
        assert_eq!(
            error,
            OpError::Invalid(format!(
                "{} is not in a git repository",
                inside_git.display()
            ))
        );
    });
}

#[test]
fn share_prints_an_entry_that_pins_the_pushed_commit_and_installs_through_approval() {
    TestAppContext::run(|cx| {
        let remote = tempfile::tempdir().unwrap();
        git(remote.path(), &["init", "--quiet", "--bare"]);
        let work = tempfile::tempdir().unwrap();
        git(work.path(), &["init", "--quiet", "--initial-branch=main"]);
        let folder = work.path().join("echo");
        write_plugin(&folder, &sample_manifest());
        git(work.path(), &["add", "."]);
        git(work.path(), &["commit", "--quiet", "-m", "one"]);
        let commit = git(work.path(), &["rev-parse", "HEAD"]);
        let url = git_url(remote.path());
        git(work.path(), &["remote", "add", "origin", &url]);
        open(cx, &[]);
        let share = |path: &Path| Op::Plugin(PluginOp::Share { path: path.into() });

        let unpushed = run(cx, share(&folder)).unwrap_err();
        assert!(unpushed.to_string().contains("push commit"), "{unpushed}");
        git(
            work.path(),
            &["push", "--quiet", &remote.path().to_string_lossy(), "main"],
        );
        git(work.path(), &["fetch", "--quiet", "origin"]);
        std::fs::write(folder.join("notes.txt"), "draft").unwrap();
        let changed = run(cx, share(&folder)).unwrap_err();
        assert!(
            changed.to_string().contains("commit the changes"),
            "{changed}"
        );
        std::fs::remove_file(folder.join("notes.txt")).unwrap();

        let Ok(OpResult::Shared { entry, install }) = run(cx, share(&folder)) else {
            panic!("share")
        };
        let source = format!("git:{url}@{commit}");
        assert_eq!(
            serde_json::to_value(&entry).unwrap(),
            json!({ "name": "echo", "description": "Echo things back.", "source": source, "plugin": "echo" })
        );
        assert_eq!(install, format!("kg plugin install {source} --plugin echo"));

        let installing = plugin_op(cx, self::install(source, Some(thread()), Some("echo")));
        let asked = answer(cx, "approve");
        assert_eq!(asked.title, format!("Install Echo 1.0.0 ({ID})?"));
        let detail = asked.detail.expect("the card's parts");
        assert_eq!(
            detail.source,
            Some(format!("From {url} at {commit}, commit {commit}."))
        );
        assert_eq!(detail.caution, None);
        cx.foreground_executor().block_test(installing).unwrap();
        assert_eq!(records(cx)[0].commit.as_deref(), Some(commit.as_str()));
    });
}

#[test]
fn share_keeps_the_ssh_user_and_drops_a_token() {
    TestAppContext::run(|cx| {
        let work = tempfile::tempdir().unwrap();
        git(work.path(), &["init", "--quiet", "--initial-branch=main"]);
        write_plugin(work.path(), &sample_manifest());
        git(work.path(), &["add", "."]);
        git(work.path(), &["commit", "--quiet", "-m", "one"]);
        let commit = git(work.path(), &["rev-parse", "HEAD"]);
        git(
            work.path(),
            &[
                "remote",
                "add",
                "origin",
                "ssh://git:hunter2@example.com/acme/echo",
            ],
        );
        git(
            work.path(),
            &["update-ref", "refs/remotes/origin/main", "HEAD"],
        );
        open(cx, &[]);

        let Ok(OpResult::Shared { entry, install }) = run(
            cx,
            Op::Plugin(PluginOp::Share {
                path: work.path().into(),
            }),
        ) else {
            panic!("share")
        };
        let source = format!("git:ssh://git@example.com/acme/echo@{commit}");
        assert_eq!(entry.source, source);
        assert_eq!(entry.plugin, None);
        assert_eq!(install, format!("kg plugin install {source}"));
    });
}
