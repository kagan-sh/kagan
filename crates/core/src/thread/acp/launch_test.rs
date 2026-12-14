use super::*;

fn repo_with_worktree() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let root = tempfile::tempdir().unwrap();
    let git = root.path().join("repo").join(".git");
    let linked = git.join("worktrees").join("wt");
    std::fs::create_dir_all(&linked).unwrap();
    std::fs::write(linked.join("commondir"), "../..\n").unwrap();
    std::fs::write(linked.join("HEAD"), "ref: refs/heads/wt\n").unwrap();
    for entry in ["objects", "refs"] {
        std::fs::create_dir_all(git.join(entry)).unwrap();
    }
    std::fs::write(git.join("HEAD"), "ref: refs/heads/main\n").unwrap();
    let folder = root.path().join("wt");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join(".git"),
        format!("gitdir: {}\n", linked.display()),
    )
    .unwrap();
    std::fs::write(
        linked.join("gitdir"),
        format!("{}\n", folder.join(".git").display()),
    )
    .unwrap();
    let common = dunce::canonicalize(&git).unwrap();
    (root, folder, common)
}

#[test]
fn linked_worktree_mounts_its_common_dir() {
    let (_root, folder, common) = repo_with_worktree();
    assert_eq!(worktree_common_dir(&folder), Some(common.clone()));
    let mut args = vec![OsString::from("acp")];
    mount_worktree_git_dir("agy", &folder, &mut args);
    assert_eq!(
        args,
        vec![
            OsString::from("acp"),
            OsString::from("--add-dir"),
            common.into_os_string(),
        ]
    );
}

#[test]
fn plain_repo_needs_no_mount() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("repo");
    std::fs::create_dir_all(folder.join(".git")).unwrap();
    assert_eq!(worktree_common_dir(&folder), None);
    let mut args = vec![OsString::from("acp")];
    mount_worktree_git_dir("agy", &folder, &mut args);
    assert_eq!(args, vec![OsString::from("acp")]);
}

#[test]
fn folder_without_git_needs_no_mount() {
    let root = tempfile::tempdir().unwrap();
    assert_eq!(worktree_common_dir(root.path()), None);
    let mut args = vec![OsString::from("acp")];
    mount_worktree_git_dir("agy", root.path(), &mut args);
    assert_eq!(args, vec![OsString::from("acp")]);
}

#[test]
fn other_agents_keep_their_args() {
    let (_root, folder, _common) = repo_with_worktree();
    let mut args = vec![OsString::from("acp")];
    mount_worktree_git_dir("claude --model opus", &folder, &mut args);
    assert_eq!(args, vec![OsString::from("acp")]);
}

#[test]
fn a_personal_add_dir_is_not_repeated() {
    let (_root, folder, common) = repo_with_worktree();
    let mut spaced = vec![OsString::from("acp"), OsString::from("--add-dir")];
    spaced.push(common.clone().into_os_string());
    mount_worktree_git_dir("agy --add-dir", &folder, &mut spaced);
    assert_eq!(spaced.len(), 3);
    let mut joined = vec![
        OsString::from("acp"),
        OsString::from(format!("--add-dir={}", common.display())),
    ];
    mount_worktree_git_dir("agy", &folder, &mut joined);
    assert_eq!(joined.len(), 2);
}

#[test]
fn a_bare_gitdir_without_a_back_reference_mounts_nothing() {
    let root = tempfile::tempdir().unwrap();
    let gitdir = root
        .path()
        .join("repo")
        .join(".git")
        .join("worktrees")
        .join("wt");
    std::fs::create_dir_all(&gitdir).unwrap();
    std::fs::write(gitdir.join("HEAD"), "ref: refs/heads/wt\n").unwrap();
    let folder = root.path().join("wt");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join(".git"),
        format!("gitdir: {}\n", gitdir.display()),
    )
    .unwrap();
    assert_eq!(worktree_common_dir(&folder), None);
}

#[test]
fn a_relative_gitdir_resolves_against_the_folder() {
    let root = tempfile::tempdir().unwrap();
    let git = root.path().join("repo").join(".git");
    let linked = git.join("worktrees").join("wt");
    std::fs::create_dir_all(&linked).unwrap();
    std::fs::write(linked.join("commondir"), "../..\n").unwrap();
    std::fs::write(linked.join("HEAD"), "ref: refs/heads/wt\n").unwrap();
    for entry in ["objects", "refs"] {
        std::fs::create_dir_all(git.join(entry)).unwrap();
    }
    std::fs::write(git.join("HEAD"), "ref: refs/heads/main\n").unwrap();
    let folder = root.path().join("wt");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join(".git"), "gitdir: ../repo/.git/worktrees/wt\n").unwrap();
    std::fs::write(
        linked.join("gitdir"),
        format!("{}\n", folder.join(".git").display()),
    )
    .unwrap();
    assert_eq!(
        worktree_common_dir(&folder),
        Some(dunce::canonicalize(&git).unwrap())
    );
}

#[test]
fn crlf_endings_and_tabs_are_trimmed() {
    let (_root, folder, common) = repo_with_worktree();
    let dotgit = std::fs::read_to_string(folder.join(".git")).unwrap();
    let gitdir = dotgit
        .lines()
        .find_map(|line| line.strip_prefix("gitdir:").map(str::trim))
        .unwrap();
    std::fs::write(folder.join(".git"), format!("gitdir:\t{gitdir}\r\n")).unwrap();
    let linked = Path::new(gitdir);
    std::fs::write(linked.join("commondir"), "../..\r\n").unwrap();
    assert_eq!(worktree_common_dir(&folder), Some(common));
}

#[test]
fn an_absolute_commondir_is_used() {
    let root = tempfile::tempdir().unwrap();
    let git = root.path().join("repo").join(".git");
    let linked = git.join("worktrees").join("wt");
    std::fs::create_dir_all(&linked).unwrap();
    for entry in ["objects", "refs"] {
        std::fs::create_dir_all(git.join(entry)).unwrap();
    }
    std::fs::write(git.join("HEAD"), "ref: refs/heads/main\n").unwrap();
    std::fs::write(linked.join("HEAD"), "ref: refs/heads/wt\n").unwrap();
    std::fs::write(linked.join("commondir"), format!("{}\n", git.display())).unwrap();
    let folder = root.path().join("wt");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join(".git"),
        format!("gitdir: {}\n", linked.display()),
    )
    .unwrap();
    std::fs::write(
        linked.join("gitdir"),
        format!("{}\n", folder.join(".git").display()),
    )
    .unwrap();
    assert_eq!(
        worktree_common_dir(&folder),
        Some(dunce::canonicalize(&git).unwrap())
    );
}

#[test]
fn a_named_common_dir_without_a_back_reference_mounts_nothing() {
    let root = tempfile::tempdir().unwrap();
    let git = root.path().join("repo").join(".git");
    std::fs::create_dir_all(&git).unwrap();
    for entry in ["objects", "refs"] {
        std::fs::create_dir_all(git.join(entry)).unwrap();
    }
    std::fs::write(git.join("HEAD"), "ref: refs/heads/main\n").unwrap();
    let folder = root.path().join("wt");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join(".git"), format!("gitdir: {}\n", git.display())).unwrap();
    assert_eq!(worktree_common_dir(&folder), None);
}

#[test]
fn a_dotgit_pointing_at_a_plain_folder_mounts_nothing() {
    let root = tempfile::tempdir().unwrap();
    let plain = root.path().join("plain");
    std::fs::create_dir_all(&plain).unwrap();
    let folder = root.path().join("wt");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join(".git"),
        format!("gitdir: {}\n", plain.display()),
    )
    .unwrap();
    assert_eq!(worktree_common_dir(&folder), None);
    let mut args = vec![OsString::from("acp")];
    mount_worktree_git_dir("agy", &folder, &mut args);
    assert_eq!(args, vec![OsString::from("acp")]);
}

#[test]
fn a_common_dir_without_objects_mounts_nothing() {
    let root = tempfile::tempdir().unwrap();
    let git = root.path().join("repo").join(".git");
    std::fs::create_dir_all(&git).unwrap();
    std::fs::write(git.join("HEAD"), "ref: refs/heads/main\n").unwrap();
    let folder = root.path().join("wt");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join(".git"), format!("gitdir: {}\n", git.display())).unwrap();
    assert_eq!(worktree_common_dir(&folder), None);
}

#[test]
fn a_separate_common_dir_mounts_only_with_a_back_reference() {
    let root = tempfile::tempdir().unwrap();
    let common = root.path().join("separate");
    for entry in ["objects", "refs", "worktrees/wt"] {
        std::fs::create_dir_all(common.join(entry)).unwrap();
    }
    std::fs::write(common.join("HEAD"), "ref: refs/heads/main\n").unwrap();
    let folder = root.path().join("wt");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join(".git"),
        format!("gitdir: {}\n", common.display()),
    )
    .unwrap();
    assert_eq!(worktree_common_dir(&folder), None);
    std::fs::write(
        common.join("worktrees").join("wt").join("gitdir"),
        format!("{}\n", folder.join(".git").display()),
    )
    .unwrap();
    assert_eq!(
        worktree_common_dir(&folder),
        Some(dunce::canonicalize(&common).unwrap())
    );
}

#[cfg(unix)]
#[test]
fn a_symlinked_dotgit_mounts_nothing() {
    let (_root, folder, _common) = repo_with_worktree();
    let target = folder.join(".git");
    let text = std::fs::read_to_string(&target).unwrap();
    std::fs::remove_file(&target).unwrap();
    let link = folder.join("real-git");
    std::fs::write(&link, text).unwrap();
    std::os::unix::fs::symlink(&link, &target).unwrap();
    assert_eq!(worktree_common_dir(&folder), None);
}

#[test]
fn a_missing_gitdir_mounts_nothing() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("wt");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join(".git"),
        format!("gitdir: {}\n", root.path().join("gone").display()),
    )
    .unwrap();
    assert_eq!(worktree_common_dir(&folder), None);
    let mut args = vec![OsString::from("acp")];
    mount_worktree_git_dir("agy", &folder, &mut args);
    assert_eq!(args, vec![OsString::from("acp")]);
}

#[test]
fn a_missing_commondir_target_mounts_nothing() {
    let root = tempfile::tempdir().unwrap();
    let gitdir = root.path().join("repo").join(".git").join("wt");
    std::fs::create_dir_all(&gitdir).unwrap();
    std::fs::write(gitdir.join("commondir"), "../gone\n").unwrap();
    let folder = root.path().join("wt");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join(".git"),
        format!("gitdir: {}\n", gitdir.display()),
    )
    .unwrap();
    assert_eq!(worktree_common_dir(&folder), None);
}

#[test]
fn an_inside_folder_target_mounts_nothing() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("wt");
    let inner = folder.join("inner");
    std::fs::create_dir_all(&inner).unwrap();
    std::fs::write(folder.join(".git"), "gitdir: ./inner\n").unwrap();
    assert_eq!(worktree_common_dir(&folder), None);
    let mut args = vec![OsString::from("acp")];
    mount_worktree_git_dir("agy", &folder, &mut args);
    assert_eq!(args, vec![OsString::from("acp")]);
}

#[test]
fn agy_by_path_or_extension_still_mounts() {
    let (_root, folder, common) = repo_with_worktree();
    for line in ["/usr/local/bin/agy", "agy.exe", "agy --effort medium"] {
        let mut args = vec![OsString::from("acp")];
        mount_worktree_git_dir(line, &folder, &mut args);
        assert_eq!(
            args,
            vec![
                OsString::from("acp"),
                OsString::from("--add-dir"),
                common.clone().into_os_string(),
            ],
            "{line}"
        );
    }
    let mut args = vec![OsString::from("acp")];
    mount_worktree_git_dir("/usr/local/bin/claude", &folder, &mut args);
    assert_eq!(args, vec![OsString::from("acp")]);
}

#[test]
fn an_uncanonicalized_add_dir_is_not_repeated() {
    let (root, folder, common) = repo_with_worktree();
    let dotdot = root.path().join("repo").join("sub").join("..").join(".git");
    std::fs::create_dir_all(root.path().join("repo").join("sub")).unwrap();
    let mut spaced = vec![OsString::from("acp"), OsString::from("--add-dir")];
    spaced.push(dotdot.clone().into_os_string());
    mount_worktree_git_dir("agy", &folder, &mut spaced);
    assert_eq!(spaced.len(), 3);
    let relative = Path::new("../repo/.git");
    assert!(same_dir(&folder, relative.as_os_str(), &common));
    let mut joined = vec![
        OsString::from("acp"),
        OsString::from(format!("--add-dir={}", relative.display())),
    ];
    mount_worktree_git_dir("agy", &folder, &mut joined);
    assert_eq!(joined.len(), 2);
    assert!(same_dir(&folder, dotdot.as_os_str(), &common));
    assert!(!same_dir(&folder, OsStr::new("../other/.git"), &common));
}

#[cfg(unix)]
#[test]
fn a_symlinked_add_dir_is_not_repeated() {
    let (root, folder, common) = repo_with_worktree();
    let link = root.path().join("linked-git");
    std::os::unix::fs::symlink(&common, &link).unwrap();
    assert!(same_dir(&folder, link.as_os_str(), &common));
    let mut args = vec![
        OsString::from("acp"),
        OsString::from(format!("--add-dir={}", link.display())),
    ];
    mount_worktree_git_dir("agy", &folder, &mut args);
    assert_eq!(args.len(), 2);
}
