use std::path::Path;

use super::files::claude_settings;

#[test]
fn kimi_re_adds_its_user_roots() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".agents/skills/probe")).unwrap();
    std::fs::create_dir_all(dir.path().join(".kimi-code/skills/probe")).unwrap();
    let home_var = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    let previous_home = std::env::var_os(home_var);
    let previous_kimi = std::env::var_os("KIMI_CODE_HOME");
    // SAFETY: nextest runs each test in its own process, so this test owns these
    // process-global variables; the unsafe block below puts them back.
    unsafe {
        std::env::set_var(home_var, dir.path());
        std::env::remove_var("KIMI_CODE_HOME");
    }
    let args = super::files::kimi_skills(&dir.path().join("catalog"), dir.path(), None);
    // SAFETY: see above.
    unsafe {
        match previous_home {
            Some(value) => std::env::set_var(home_var, value),
            None => std::env::remove_var(home_var),
        }
        match previous_kimi {
            Some(value) => std::env::set_var("KIMI_CODE_HOME", value),
            None => std::env::remove_var("KIMI_CODE_HOME"),
        }
    }
    let dirs = args
        .chunks(2)
        .map(|pair| pair[1].clone())
        .collect::<Vec<_>>();
    assert!(
        dirs.iter()
            .any(|arg| arg == &dir.path().join(".agents/skills").into_os_string())
    );
    assert!(
        dirs.iter()
            .any(|arg| arg == &dir.path().join(".kimi-code/skills").into_os_string())
    );
}

#[test]
fn a_turn_hook_runs_kg_directly_for_any_path() {
    for cli in [
        Path::new("/opt/my kg/kg"),
        Path::new("C:\\Program Files\\kg\\kg.exe"),
        Path::new("/x/a\"b$c`d/kg"),
    ] {
        let settings: serde_json::Value = serde_json::from_str(&claude_settings(cli)).unwrap();
        let hooks = &settings["hooks"];
        for (event, phase) in [
            ("UserPromptSubmit", "start"),
            ("Stop", "end"),
            ("StopFailure", "end"),
        ] {
            let hook = &hooks[event][0]["hooks"][0];
            assert_eq!(hook["type"], "command", "{event}");
            assert_eq!(hook["command"], cli.to_string_lossy().as_ref(), "{event}");
            assert_eq!(
                hook["args"],
                serde_json::json!(["thread", "turn", phase]),
                "{event}"
            );
        }
    }
}

#[cfg(windows)]
#[test]
fn windows_environment_keeps_cmd_from_running_current_folder_programs() {
    let env = super::files::environment("thr_1", "proj_1", None, Path::new("kg"), None, None);
    assert!(
        env.iter()
            .any(|(key, value)| key == "NoDefaultCurrentDirectoryInExePath" && value == "1"),
        "{env:?}"
    );
}

#[test]
fn allow_native_subagents_omits_subagent_blocks_only() {
    let dir = tempfile::tempdir().unwrap();
    let files = super::files::AgentFiles {
        hooks: true,
        allow_native_subagents: false,
        agent: dir.path(),
        id: "thr_1",
        folder: dir.path(),
        cli: dir.path(),
        socket: None,
        note: "note",
        skills_root: dir.path(),
        kimi_home: None,
    };
    let blocked_claude = super::files::flags(super::spec::Known::Claude, &files);
    assert!(blocked_claude.iter().any(|arg| arg == "--disallowed-tools"));
    let blocked_codex = super::files::flags(super::spec::Known::Codex, &files);
    assert!(blocked_codex.iter().any(|arg| arg == "multi_agent"));

    let mut allowed = files;
    allowed.allow_native_subagents = true;
    let allowed_claude = super::files::flags(super::spec::Known::Claude, &allowed);
    assert!(!allowed_claude.iter().any(|arg| arg == "--disallowed-tools"));
    assert!(allowed_claude.iter().any(|arg| arg == "--mcp-config"));
    assert!(allowed_claude.iter().any(|arg| arg == "--settings"));
    let allowed_codex = super::files::flags(super::spec::Known::Codex, &allowed);
    assert!(!allowed_codex.iter().any(|arg| arg == "multi_agent"));
}
