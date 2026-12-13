#[cfg(unix)]
use super::fake_program;
#[cfg(unix)]
use super::{Fixture, op};
#[cfg(unix)]
use gpui_kit::TestAppContext;
#[cfg(unix)]
use kg_domain::{EventKind, Op, OpError, OpResult, ProgramOp, ProjectId, ProjectOp};

#[test]
fn a_program_splits_on_spaces_outside_quotes() {
    let Err(error) = crate::thread::resolve_program("kg-no-such-program trailing", None, None)
    else {
        panic!("resolved");
    };
    assert_eq!(
        error.to_string(),
        "program kg-no-such-program was not found"
    );
    let line = if cfg!(windows) {
        "cmd.exe /c echo"
    } else {
        "/bin/sh -c echo"
    };
    let resolved = crate::thread::resolve_program(line, None, None).unwrap();
    let expected = if cfg!(windows) {
        ["/c", "echo"]
    } else {
        ["-c", "echo"]
    };
    assert_eq!(
        resolved.args,
        expected
            .into_iter()
            .map(std::ffi::OsString::from)
            .collect::<Vec<_>>()
    );
}

#[test]
fn an_adapter_launch_finds_npx_on_every_system() {
    use crate::host::program::ProgramEnvironment;
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("npx.cmd"), b"@echo off\r\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let npx = dir.path().join("npx");
        std::fs::write(&npx, b"#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&npx, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let environment = ProgramEnvironment {
        path: dir.path().as_os_str().to_owned(),
        shell: String::new().into(),
    };
    let found = crate::thread::resolve_acp("claude", false, Some(&environment), None).unwrap();
    let name = if cfg!(windows) { "npx.cmd" } else { "npx" };
    assert_eq!(found.path, dir.path().join(name));
    assert_eq!(
        found.args,
        ["-y", "@agentclientprotocol/claude-agent-acp@0.110.1"]
            .map(std::ffi::OsString::from)
            .to_vec()
    );
}

#[test]
#[cfg(unix)]
fn quotes_keep_spaces_and_empty_words_and_backslashes_are_plain() {
    let args = |line: &str| {
        crate::thread::resolve_program(line, None, None)
            .unwrap()
            .args
            .into_iter()
            .map(|arg| arg.into_string().unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(args("/bin/sh -c 'echo a b'"), ["-c", "echo a b"]);
    assert_eq!(args("/bin/sh \"\" x"), ["", "x"]);
    assert_eq!(args("/bin/sh -c a\"b c\"d"), ["-c", "ab cd"]);
    assert_eq!(args("/bin/sh -c 'it\"s'"), ["-c", "it\"s"]);
    assert_eq!(args(r"/bin/sh -c C:\tools\x"), ["-c", r"C:\tools\x"]);
}

#[test]
fn a_program_with_a_bad_quote_or_no_name_is_refused() {
    assert_eq!(
        crate::thread::resolve_program("'/bin/sh -c x", None, None)
            .err()
            .map(|error| error.to_string()),
        Some("program has an unfinished quote".to_owned())
    );
    assert_eq!(
        crate::thread::resolve_program("\"\" -c x", None, None)
            .err()
            .map(|error| error.to_string()),
        Some("program is empty".to_owned())
    );
}

#[cfg(unix)]
#[test]
fn the_program_list_finds_known_agents_and_defaults_to_the_first_installed() {
    let dir = tempfile::tempdir().unwrap();
    fake_program(dir.path(), "claude", "echo 'claude 9.9.9 (test)'");
    let list = crate::host::program::discover(
        Some(dir.path().as_os_str()),
        None,
        Some(std::ffi::OsStr::new("/bin/sh")),
        None,
        &[],
        None,
    );
    let claude = list
        .programs
        .iter()
        .find(|p| p.command == "claude")
        .unwrap();
    assert_eq!(claude.source, kg_domain::ProgramSource::Known);
    assert!(claude.installed());
    let codex = list.programs.iter().find(|p| p.command == "codex").unwrap();
    assert!(!codex.installed());
    assert!(
        list.programs
            .iter()
            .any(|p| p.source == kg_domain::ProgramSource::Shell && p.installed())
    );
    assert_eq!(list.default.as_deref(), Some("claude"));
}

#[cfg(unix)]
#[test]
fn the_default_is_the_project_program_only_while_it_is_installed() {
    let dir = tempfile::tempdir().unwrap();
    fake_program(dir.path(), "claude", "true");
    fake_program(dir.path(), "tool", "true");
    let default_for = |project: &str| {
        crate::host::program::discover(
            Some(dir.path().as_os_str()),
            None,
            None,
            None,
            &[kg_domain::SavedProgram {
                name: "Fast".into(),
                line: project.to_owned(),
                pinned: false,
                acp: false,
                icon: None,
            }],
            Some(project),
        )
        .default
    };
    assert_eq!(default_for("tool --fast").as_deref(), Some("tool --fast"));
    assert_eq!(default_for("gone --fast").as_deref(), Some("claude"));
}

#[cfg(unix)]
#[test]
fn only_installed_known_agents_get_a_version() {
    let dir = tempfile::tempdir().unwrap();
    fake_program(dir.path(), "claude", "echo 'claude 9.9.9 (test)'");
    fake_program(dir.path(), "tool", "echo 'tool 1.0'");
    let mut list = crate::host::program::discover(
        Some(dir.path().as_os_str()),
        None,
        None,
        None,
        &[kg_domain::SavedProgram {
            name: "Tool".into(),
            line: "tool".into(),
            pinned: false,
            acp: false,
            icon: None,
        }],
        None,
    );
    crate::host::program::versions(&mut list);
    let version = |command: &str| {
        list.programs
            .iter()
            .find(|p| p.command == command)
            .and_then(|p| p.version.clone())
    };
    assert_eq!(version("claude").as_deref(), Some("claude 9.9.9 (test)"));
    assert_eq!(version("tool"), None);
    assert_eq!(version("codex"), None);
}

#[cfg(unix)]
#[test]
fn a_version_is_probed_once_per_app_run() {
    let dir = tempfile::tempdir().unwrap();
    let calls = dir.path().join("calls");
    fake_program(
        dir.path(),
        "claude",
        &format!("echo x >> '{}'; echo 'claude 1.0'", calls.display()),
    );
    let discovered = || {
        crate::host::program::discover(Some(dir.path().as_os_str()), None, None, None, &[], None)
    };
    let mut first = discovered();
    crate::host::program::versions(&mut first);
    let version = |list: &kg_domain::ProgramList| {
        list.programs
            .iter()
            .find(|program| program.command == "claude")
            .and_then(|program| program.version.clone())
    };
    assert_eq!(version(&first).as_deref(), Some("claude 1.0"));

    let mut second = discovered();
    crate::host::program::versions(&mut second);

    assert_eq!(
        version(&second).as_deref(),
        Some("claude 1.0"),
        "a later list reads the cache"
    );
    assert_eq!(
        std::fs::read_to_string(&calls).unwrap().lines().count(),
        1,
        "the program was asked once"
    );
}

#[cfg(unix)]
#[gpui_kit::test]
async fn acp_catalog_lists_installed_providers_with_their_cached_models(cx: &mut TestAppContext) {
    use kg_domain::{ThreadId, ThreadOption, ThreadOptionValue, Timestamp};

    fn model_option(value: &str, values: &[&str]) -> EventKind {
        EventKind::Options {
            options: vec![ThreadOption {
                id: "model".into(),
                name: "Model".into(),
                category: Some("model".into()),
                description: None,
                value: value.into(),
                values: values
                    .iter()
                    .map(|value| ThreadOptionValue {
                        value: (*value).into(),
                        name: (*value).into(),
                        description: None,
                    })
                    .collect(),
            }],
        }
    }

    let fixture = Fixture::new(cx).await;
    let bin = fixture.dir.path().join("bin");
    std::fs::create_dir(&bin).unwrap();
    for agent in ["claude", "codex", "opencode", "aider"] {
        fake_program(&bin, agent, "true");
    }
    let project = fixture.project.clone();
    let fixture = fixture
        .restart(cx, move |store| {
            for (id, provider, options) in [
                (
                    "thr_claude",
                    "claude",
                    Some(model_option("opus", &["opus", "sonnet"])),
                ),
                ("thr_codex", "codex", Some(model_option("gpt", &["gpt"]))),
                ("thr_shell", "aider", Some(model_option("x", &["x"]))),
            ] {
                let mut record = super::idle_thread(id, project.clone());
                record.provider = provider.into();
                store.put_thread(&record).unwrap();
                if let Some(options) = options {
                    store
                        .append_events(&ThreadId(id.into()), Timestamp(1), [options])
                        .unwrap();
                }
            }
        })
        .await;
    fixture.workspace.update(cx, |workspace, _| {
        workspace.use_program_environment(&bin, std::path::Path::new("/bin/sh"));
    });
    let OpResult::AcpCatalog(catalog) = op(Op::Program(ProgramOp::AcpCatalog), cx).await.unwrap()
    else {
        panic!("catalog");
    };
    let commands: Vec<&str> = catalog
        .iter()
        .map(|provider| provider.command.as_str())
        .collect();
    assert_eq!(commands, ["claude", "codex", "opencode"]);
    let models = |command: &str| {
        catalog
            .iter()
            .find(|provider| provider.command == command)
            .map(|provider| {
                provider
                    .models
                    .iter()
                    .map(|model| model.value.clone())
                    .collect::<Vec<_>>()
            })
            .unwrap()
    };
    assert_eq!(models("claude"), ["opus", "sonnet"]);
    assert_eq!(models("codex"), ["gpt"]);
    assert!(models("opencode").is_empty());
    assert_eq!(
        catalog
            .iter()
            .find(|provider| provider.command == "claude")
            .map(|provider| provider.label.clone()),
        Some("Claude Code".into()),
    );
}

#[cfg(unix)]
#[gpui_kit::test]
async fn acp_catalog_lists_installed_saved_acp_programs(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let bin = fixture.dir.path().join("bin");
    std::fs::create_dir(&bin).unwrap();
    fake_program(&bin, "tool", "true");
    fixture.workspace.update(cx, |workspace, _| {
        workspace.use_program_environment(&bin, std::path::Path::new("/bin/sh"));
    });
    for (name, line, acp) in [
        ("Tool", "tool --fast", true),
        ("Plain", "tool --plain", false),
    ] {
        op(
            Op::Program(ProgramOp::Save {
                name: name.into(),
                line: line.into(),
                acp,
                icon: None,
            }),
            cx,
        )
        .await
        .unwrap();
    }
    let OpResult::AcpCatalog(catalog) = op(Op::Program(ProgramOp::AcpCatalog), cx).await.unwrap()
    else {
        panic!("catalog");
    };
    let saved = |command: &str| catalog.iter().find(|provider| provider.command == command);
    assert_eq!(
        saved("tool --fast").map(|provider| provider.label.clone()),
        Some("Tool".into()),
        "an installed saved acp program joins the catalog under its name",
    );
    assert!(
        saved("tool --plain").is_none(),
        "a saved program without the acp flag stays out of the catalog",
    );
}

#[cfg(unix)]
#[gpui_kit::test]
async fn a_projects_installed_program_is_its_new_thread_default(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let bin = fixture.dir.path().join("bin");
    std::fs::create_dir(&bin).unwrap();
    fake_program(&bin, "tool", "true");
    fake_program(&bin, "claude", "true");
    fixture.workspace.update(cx, |workspace, _| {
        workspace.use_program_environment(&bin, std::path::Path::new("/bin/sh"));
    });
    op(
        Op::Program(ProgramOp::Save {
            name: "Fast".into(),
            line: "tool --fast".into(),
            acp: false,
            icon: None,
        }),
        cx,
    )
    .await
    .unwrap();
    op(
        Op::Project(ProjectOp::SetProgram {
            id: fixture.project.clone(),
            program: Some("tool --fast".into()),
        }),
        cx,
    )
    .await
    .unwrap();
    let OpResult::Programs(list) = op(
        Op::Program(ProgramOp::Discover {
            project_id: Some(fixture.project.clone()),
        }),
        cx,
    )
    .await
    .unwrap() else {
        panic!("programs")
    };
    assert_eq!(list.default.as_deref(), Some("tool --fast"));
    let missing = op(
        Op::Program(ProgramOp::Discover {
            project_id: Some(ProjectId("prj_missing".into())),
        }),
        cx,
    )
    .await
    .unwrap_err();
    assert!(matches!(missing, OpError::NotFound(_)), "{missing}");
}

#[test]
fn pinned_saved_programs_come_first_and_the_rest_keep_their_order() {
    // Nothing is installed on this PATH, so the order does not depend on the machine.
    let dir = tempfile::tempdir().unwrap();
    let saved = |name: &str, line: &str, pinned: bool| kg_domain::SavedProgram {
        name: name.into(),
        line: line.into(),
        pinned,
        acp: false,
        icon: None,
    };
    let list = crate::host::program::discover(
        Some(dir.path().as_os_str()),
        None,
        Some(std::ffi::OsStr::new("/bin/sh")),
        None,
        &[
            saved("Fast", "tool --fast", false),
            saved("Pinned", "tool --pinned", true),
            saved("Missing", "kg-no-such-program", false),
        ],
        None,
    );
    let labels: Vec<_> = list.programs.iter().map(|p| p.label.as_str()).collect();
    assert_eq!(
        labels,
        ["Pinned", "Claude Code", "Codex", "Shell", "Fast", "Missing"]
    );
    let missing = list
        .programs
        .iter()
        .find(|program| program.label == "Missing")
        .unwrap();
    assert!(!missing.installed());
}

#[test]
fn a_gemini_thread_has_no_acp_command_any_more() {
    assert_eq!(
        crate::thread::resolve_acp("gemini --model x", false, None, None).err(),
        Some(crate::thread::ResolveError::NoCommand("gemini".into())),
    );
}

#[test]
fn a_direct_acp_command_runs_verbatim_without_an_adapter_lookup() {
    use crate::host::program::ProgramEnvironment;
    let dir = tempfile::tempdir().unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let tool = dir.path().join("tool");
        std::fs::write(&tool, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    #[cfg(windows)]
    {
        std::fs::write(dir.path().join("tool.cmd"), "@echo off\r\n").unwrap();
    }
    let environment = ProgramEnvironment {
        path: dir.path().as_os_str().to_owned(),
        shell: String::new().into(),
    };
    let direct =
        crate::thread::resolve_acp("tool --fast --model x", true, Some(&environment), None)
            .unwrap();
    assert_eq!(
        direct.args,
        ["--fast", "--model", "x"]
            .map(std::ffi::OsString::from)
            .to_vec()
    );
    assert!(direct.forwarded.is_empty());
    assert!(direct.unmapped.is_empty());
    let mapped = crate::thread::resolve_acp("tool --fast", false, Some(&environment), None)
        .err()
        .unwrap();
    assert_eq!(
        mapped,
        crate::thread::ResolveError::NoCommand("tool".into())
    );
}

#[test]
fn discover_marks_saved_acp_programs_and_keeps_their_icons() {
    let dir = tempfile::tempdir().unwrap();
    let icon = std::path::PathBuf::from("/icons/agent.svg");
    let list = crate::host::program::discover(
        Some(dir.path().as_os_str()),
        None,
        Some(std::ffi::OsStr::new("/bin/sh")),
        None,
        &[
            kg_domain::SavedProgram {
                name: "Agent".into(),
                line: "tool --acp".into(),
                pinned: false,
                acp: true,
                icon: Some(icon.clone()),
            },
            kg_domain::SavedProgram {
                name: "Plain".into(),
                line: "tool --plain".into(),
                pinned: false,
                acp: false,
                icon: None,
            },
        ],
        None,
    );
    let agent = list
        .programs
        .iter()
        .find(|program| program.label == "Agent")
        .unwrap();
    assert!(agent.acp);
    assert_eq!(agent.icon, Some(icon));
    let plain = list
        .programs
        .iter()
        .find(|program| program.label == "Plain")
        .unwrap();
    assert!(!plain.acp);
    assert_eq!(plain.icon, None);
    let shell = list
        .programs
        .iter()
        .find(|program| program.source == kg_domain::ProgramSource::Shell)
        .unwrap();
    assert!(!shell.acp);
    assert_eq!(shell.icon, None);
}

#[cfg(unix)]
#[test]
fn a_known_program_in_its_install_folder_is_found_without_the_login_path() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let bin = home.join(".opencode/bin");
    std::fs::create_dir_all(&bin).unwrap();
    fake_program(&bin, "opencode", "true");
    let empty = dir.path().join("empty");
    std::fs::create_dir(&empty).unwrap();
    let installed = |home: Option<&std::path::Path>| {
        crate::host::program::discover(Some(empty.as_os_str()), None, None, home, &[], None)
            .programs
            .into_iter()
            .find(|p| p.command == "opencode")
            .and_then(|p| p.path)
    };
    assert_eq!(installed(Some(&home)), Some(bin.join("opencode")));
    assert_eq!(installed(None), None);
}

#[cfg(unix)]
#[test]
fn a_run_finds_a_known_program_in_its_install_folder() {
    use crate::host::program::ProgramEnvironment;
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let bin = home.join(".opencode/bin");
    std::fs::create_dir_all(&bin).unwrap();
    fake_program(&bin, "opencode", "true");
    let empty = dir.path().join("empty");
    std::fs::create_dir(&empty).unwrap();
    let environment = ProgramEnvironment {
        path: empty.as_os_str().to_owned(),
        shell: "/bin/sh".into(),
    };
    let found =
        crate::thread::resolve_program("opencode --model x", Some(&environment), Some(&home))
            .unwrap();
    assert_eq!(found.path, bin.join("opencode"));
    assert!(crate::thread::resolve_program("opencode", Some(&environment), None).is_err());
}

#[cfg(unix)]
#[gpui_kit::test]
async fn a_program_in_the_home_install_folder_is_listed_from_the_workspace_home(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new(cx).await;
    let dir = fixture.dir.path();
    let home = dir.join("home");
    let bin = home.join(".opencode/bin");
    std::fs::create_dir_all(&bin).unwrap();
    fake_program(&bin, "opencode", "true");
    let empty = dir.join("empty");
    std::fs::create_dir(&empty).unwrap();
    fixture.workspace.update(cx, |workspace, _| {
        workspace.use_program_environment(&empty, std::path::Path::new("/bin/sh"));
        workspace.homes.insert("HOME", home.clone());
    });
    let OpResult::Programs(list) = op(Op::Program(ProgramOp::Discover { project_id: None }), cx)
        .await
        .unwrap()
    else {
        panic!("programs")
    };
    let opencode = list
        .programs
        .iter()
        .find(|p| p.command == "opencode")
        .and_then(|p| p.path.clone());
    assert_eq!(opencode, Some(bin.join("opencode")));
}

#[cfg(unix)]
#[test]
fn more_documented_folders_find_grok_goose_amp_and_agy_without_the_login_path() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let empty = dir.path().join("empty");
    std::fs::create_dir(&empty).unwrap();
    let folders = [
        ("grok", ".local/bin"),
        ("goose", ".local/bin"),
        ("amp", ".amp/bin"),
        ("agy", ".local/bin"),
    ];
    for (command, folder) in folders {
        let bin = home.join(folder);
        std::fs::create_dir_all(&bin).unwrap();
        fake_program(&bin, command, "true");
    }
    let list =
        crate::host::program::discover(Some(empty.as_os_str()), None, None, Some(&home), &[], None);
    for (command, folder) in folders {
        let found = list
            .programs
            .iter()
            .find(|p| p.command == command)
            .and_then(|p| p.path.clone());
        assert_eq!(found, Some(home.join(folder).join(command)), "{command}");
    }
}

#[cfg(unix)]
#[test]
fn a_version_is_read_from_a_program_in_its_documented_folder() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let bin = home.join(".opencode/bin");
    std::fs::create_dir_all(&bin).unwrap();
    fake_program(&bin, "opencode", "echo 'opencode 1.4.2'");
    let empty = dir.path().join("empty");
    std::fs::create_dir(&empty).unwrap();
    let mut list =
        crate::host::program::discover(Some(empty.as_os_str()), None, None, Some(&home), &[], None);
    crate::host::program::versions(&mut list);
    let version = list
        .programs
        .iter()
        .find(|p| p.command == "opencode")
        .and_then(|p| p.version.clone());
    assert_eq!(version.as_deref(), Some("opencode 1.4.2"));
}

#[cfg(unix)]
#[gpui_kit::test]
async fn a_thread_without_a_title_is_named_by_its_program_not_its_path(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let path = fixture.dir.path().join("codex");
    fake_program(fixture.dir.path(), "codex", "true");
    let line = format!("{} --fast", path.display());
    let OpResult::Thread(started) = op(
        Op::Thread(kg_domain::ThreadOp::Run(Box::new(kg_domain::Run {
            link: kg_domain::Link::Terminal,
            project_id: fixture.project.clone(),
            program: line,
            title: None,
            environment: kg_domain::EnvironmentSpec::ProjectDefault,
            visibility: None,
            parent_thread_id: None,
            quiet: true,
            lifecycle_owner_thread_id: None,
            options: Vec::new(),
            prompt: None,
            prompt_file: None,
            metadata: None,
        }))),
        cx,
    )
    .await
    .unwrap() else {
        panic!("thread")
    };
    assert_eq!(started.title, "Codex");
}

#[cfg(unix)]
#[gpui_kit::test]
async fn removing_a_saved_program_waits_for_the_person(cx: &mut TestAppContext) {
    let _fixture = Fixture::new(cx).await;
    op(
        Op::Program(ProgramOp::Save {
            name: "Zed".into(),
            line: "tool --zed".into(),
            acp: false,
            icon: None,
        }),
        cx,
    )
    .await
    .unwrap();
    let removal = cx.update(|cx| {
        crate::Workspace::dispatch(Op::Program(ProgramOp::Remove { name: "Zed".into() }), cx)
    });
    cx.run_until_parked();
    assert_eq!(
        saved_names(cx).await,
        ["Zed"],
        "nothing is removed before the person answers"
    );
    let approval = cx.read(|cx| {
        crate::Workspace::global(cx)
            .read(cx)
            .approvals()
            .next()
            .unwrap()
            .id
            .clone()
    });
    cx.update(|cx| crate::Workspace::answer_standalone(approval, "approve".into(), cx))
        .await
        .unwrap();
    removal.await.unwrap();
    assert!(saved_names(cx).await.is_empty());
}

#[cfg(unix)]
async fn saved_names(cx: &mut TestAppContext) -> Vec<String> {
    let OpResult::Programs(list) = op(Op::Program(ProgramOp::List { project_id: None }), cx)
        .await
        .unwrap()
    else {
        panic!("programs")
    };
    list.programs
        .into_iter()
        .filter(|program| program.source == kg_domain::ProgramSource::Saved)
        .map(|program| program.label)
        .collect()
}

#[cfg(unix)]
#[gpui_kit::test]
async fn a_thread_from_a_saved_program_takes_its_saved_name_and_stays_renamable(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new(cx).await;
    let path = fixture.dir.path().join("codex");
    fake_program(fixture.dir.path(), "codex", "true");
    let line = format!("{} --fast", path.display());
    op(
        Op::Program(ProgramOp::Save {
            name: "Zed".into(),
            line: line.clone(),
            acp: false,
            icon: None,
        }),
        cx,
    )
    .await
    .unwrap();
    let OpResult::Thread(started) = op(
        Op::Thread(kg_domain::ThreadOp::Run(Box::new(kg_domain::Run {
            link: kg_domain::Link::Terminal,
            project_id: fixture.project.clone(),
            program: line,
            title: None,
            environment: kg_domain::EnvironmentSpec::ProjectDefault,
            visibility: None,
            parent_thread_id: None,
            quiet: true,
            lifecycle_owner_thread_id: None,
            options: Vec::new(),
            prompt: None,
            prompt_file: None,
            metadata: None,
        }))),
        cx,
    )
    .await
    .unwrap() else {
        panic!("thread")
    };
    assert_eq!(started.title, "Zed");
    assert!(
        !started.title_locked,
        "a thread the program named can still be renamed"
    );
}

#[cfg(unix)]
#[gpui_kit::test]
async fn a_thread_started_with_flags_adds_no_card(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    fake_program(fixture.dir.path(), "claude", "true");
    let line = format!("{} --model x", fixture.dir.path().join("claude").display());
    op(
        Op::Thread(kg_domain::ThreadOp::Run(Box::new(kg_domain::Run {
            link: kg_domain::Link::Terminal,
            project_id: fixture.project.clone(),
            program: line.clone(),
            title: None,
            environment: kg_domain::EnvironmentSpec::ProjectDefault,
            visibility: None,
            parent_thread_id: None,
            quiet: true,
            lifecycle_owner_thread_id: None,
            options: Vec::new(),
            prompt: None,
            prompt_file: None,
            metadata: None,
        }))),
        cx,
    )
    .await
    .unwrap();
    let OpResult::Programs(list) = op(Op::Program(ProgramOp::List { project_id: None }), cx)
        .await
        .unwrap()
    else {
        panic!("programs")
    };
    assert!(list.programs.iter().all(|p| p.command != line));
}
