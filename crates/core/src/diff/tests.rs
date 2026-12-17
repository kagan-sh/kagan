use std::path::Path;
use std::process::Command;

use kg_domain::{DiffFileView, DiffQuery, DiffScope, RepoNote, ThreadId};

use super::repos::MAX_DISCOVERIES;
use super::{Cache, MAX_BYTES, MAX_ENTRIES, cached, changed};

fn run_git(root: &Path, args: &[&str]) {
    let status = Command::new("git")
        .current_dir(root)
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .env("GIT_AUTHOR_NAME", "test")
        .env("GIT_AUTHOR_EMAIL", "test@example.com")
        .env("GIT_COMMITTER_NAME", "test")
        .env("GIT_COMMITTER_EMAIL", "test@example.com")
        .status()
        .expect("git");
    assert!(status.success(), "{args:?}");
}

fn commit_file(root: &Path, name: &str, body: &str) {
    std::fs::write(root.join(name), body).expect("write");
    run_git(root, &["add", "."]);
    run_git(root, &["commit", "-qm", name]);
}

#[test]
fn a_linked_worktree_under_the_project_folder_is_the_default_checkout() {
    let dir = tempfile::tempdir().expect("temp");
    let main = dir.path().join("main");
    std::fs::create_dir(&main).expect("main");
    run_git(&main, &["init", "-q", "-b", "main"]);
    commit_file(&main, "base.txt", "base\n");
    let project = dir.path().join("project");
    std::fs::create_dir(&project).expect("project");
    let linked = project.join("linked");
    run_git(
        &main,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "linked",
            linked.to_str().expect("path"),
        ],
    );
    std::fs::write(linked.join("linked.txt"), "changed\n").expect("write");

    let cache = Cache::new();
    let query = DiffQuery::new(ThreadId("thr_test".into()), DiffScope::Uncommitted);
    let listed = changed(&cache, &project, None, &query).expect("changes");
    assert_eq!(listed.repos.len(), 1);
    let section = &listed.repos[0];
    assert_eq!(section.name, "linked");
    assert_eq!(
        section.worktree,
        dunce::canonicalize(&linked).expect("linked")
    );
    assert!(
        section.files.iter().any(|file| file.path == "linked.txt"),
        "{:?}",
        section.files
    );
}

#[test]
fn a_deleted_sub_repo_is_skipped_instead_of_reported_as_missing_git() {
    let dir = tempfile::tempdir().expect("temp");
    let project = dir.path().join("project");
    std::fs::create_dir(&project).expect("project");
    for name in ["alpha", "beta"] {
        let repo = project.join(name);
        std::fs::create_dir(&repo).expect(name);
        run_git(&repo, &["init", "-q", "-b", "main"]);
        commit_file(&repo, &format!("{name}.txt"), "base\n");
        std::fs::write(repo.join(format!("{name}.txt")), "changed\n").expect("edit");
    }
    let cache = Cache::new();
    let query = DiffQuery::new(ThreadId("thr_test".into()), DiffScope::Uncommitted);
    let discovery = cache.discover(&project);
    let beta = discovery
        .repos
        .into_iter()
        .find(|repo| repo.name == "beta")
        .expect("beta");
    std::fs::remove_dir_all(project.join("beta")).expect("delete beta");
    assert!(
        super::repo_changes(&cache, &project, beta, None, &query).is_none(),
        "a gone repo has no section"
    );
    let after = changed(&cache, &project, None, &query).expect("changes");
    assert_eq!(
        after
            .repos
            .iter()
            .map(|repo| repo.name.as_str())
            .collect::<Vec<_>>(),
        ["alpha"]
    );
    assert!(after.repos.iter().all(|repo| repo.note.is_none()));
}

#[test]
fn a_repository_without_a_base_branch_is_a_no_base_note_and_a_bad_base_is_failed() {
    let dir = tempfile::tempdir().expect("temp");
    let project = dir.path().join("project");
    let legacy = project.join("legacy");
    std::fs::create_dir_all(&legacy).expect("legacy");
    run_git(&legacy, &["init", "-q", "-b", "trunk"]);
    commit_file(&legacy, "legacy.txt", "one\n");
    std::fs::write(legacy.join("legacy.txt"), "two\n").expect("write");
    let cache = Cache::new();
    let mut query = DiffQuery::new(ThreadId("thr_test".into()), DiffScope::Branch);
    let listed = changed(&cache, &project, None, &query).expect("changes");
    assert_eq!(listed.repos.len(), 1);
    assert_eq!(listed.repos[0].note, Some(RepoNote::NoBase));
    query.base = Some("missing".into());
    let failed = changed(&cache, &project, None, &query).expect("changes");
    assert_eq!(
        failed.repos[0].note,
        Some(RepoNote::Failed(
            "The base branch missing does not exist".into()
        ))
    );
}

#[test]
fn the_discovery_cache_holds_a_bounded_number_of_folders() {
    let cache = Cache::new();
    let dir = tempfile::tempdir().expect("temp");
    for index in 0..200 {
        let folder = dir.path().join(format!("project-{index}"));
        std::fs::create_dir(&folder).expect("folder");
        cache.discover(&folder);
    }
    assert!(
        cache.discoveries.len() <= MAX_DISCOVERIES,
        "{} folders kept",
        cache.discoveries.len()
    );
}

#[test]
fn discovery_is_cached_until_the_folder_changes_or_the_ttl_ends() {
    let dir = tempfile::tempdir().expect("temp");
    let project = dir.path().join("project");
    std::fs::create_dir(&project).expect("project");
    let cache = Cache::new();
    let first = cache.discover(&project);
    assert!(!first.self_repo && first.repos.is_empty());
    assert_eq!(cache.discoveries.loads(), 1);
    cache.discover(&project);
    assert_eq!(
        cache.discoveries.loads(),
        1,
        "a second tick reuses discovery"
    );

    let api = project.join("api");
    std::fs::create_dir(&api).expect("api");
    run_git(&api, &["init", "-q", "-b", "main"]);
    let rediscovered = cache.discover(&project);
    assert_eq!(cache.discoveries.loads(), 2, "a direct entry changed");
    assert_eq!(rediscovered.repos.len(), 1);
    assert_eq!(rediscovered.repos[0].name, "api");

    cache.discoveries.expire();
    cache.discover(&project);
    assert_eq!(
        cache.discoveries.loads(),
        3,
        "discovery expires after its ttl"
    );
}

#[test]
fn the_cache_holds_a_bounded_number_of_scopes() {
    let cache = Cache::new();
    for index in 0..200 {
        cached(&cache, &format!("scope-{index}"), "left", "right", |_| ());
    }
    assert!(cache.len() <= MAX_ENTRIES, "{} scopes kept", cache.len());
}

#[test]
fn a_cache_keeps_its_scopes_until_it_is_full() {
    let cache = Cache::new();
    for index in 0..3 {
        cached(&cache, &format!("scope-{index}"), "left", "right", |_| ());
    }
    assert_eq!(cache.len(), 3);
    for index in 3..MAX_ENTRIES {
        cached(&cache, &format!("scope-{index}"), "left", "right", |_| ());
    }
    cached(&cache, "scope-0", "left", "right", |_| ());
    assert_eq!(cache.len(), MAX_ENTRIES);
    cached(&cache, "scope-new", "left", "right", |_| ());
    assert_eq!(cache.len(), 1);
}

#[test]
fn a_cache_past_its_byte_budget_starts_over() {
    let cache = Cache::new();
    cached(&cache, "scope", "left", "right", |entry| {
        let view = DiffFileView {
            file: Some("x".repeat(MAX_BYTES + 1)),
            ..DiffFileView::empty("wide.txt")
        };
        entry.files.insert("wide.txt".into(), view);
    });
    assert_eq!(cache.len(), 0, "a view past the budget is not kept");
}

// The total lives beside the scopes, so a view replaced by a smaller one must give its bytes back.
#[test]
fn a_replaced_wide_view_leaves_the_byte_count() {
    let cache = Cache::new();
    cached(&cache, "scope", "left", "right", |entry| {
        let view = DiffFileView {
            file: Some("x".repeat(MAX_BYTES)),
            ..DiffFileView::empty("wide.txt")
        };
        entry.files.insert("wide.txt".into(), view);
    });
    cached(&cache, "scope", "other-left", "other-right", |entry| {
        let view = DiffFileView {
            file: Some("x".into()),
            ..DiffFileView::empty("small.txt")
        };
        entry.files.insert("small.txt".into(), view);
    });
    assert_eq!(cache.len(), 1, "the replaced view's bytes left the total");
}
