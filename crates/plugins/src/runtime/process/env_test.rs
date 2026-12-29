use super::*;

#[test]
fn a_plugin_program_gets_no_host_socket_or_data_folder() {
    for name in ["KG_DATA_DIR", "KG_SOCKET", "KAGAN_STATE", "kg_thread_id"] {
        assert!(!env_allowed(std::ffi::OsStr::new(name)), "{name}");
        assert!(is_kagan_env(std::ffi::OsStr::new(name)), "{name}");
    }
    let vars = [
        (OsString::from("KG_DATA_DIR"), OsString::from("/data")),
        (OsString::from("KAGAN_STATE"), OsString::from("state")),
        (OsString::from("HOME"), OsString::from("/home")),
    ];
    assert_eq!(
        filtered_env(
            vars.iter().cloned(),
            EnvMode::Isolated,
            ProgramOrigin::HostSearch
        ),
        [(OsString::from("HOME"), OsString::from("/home"))],
        "the allowlist keeps HOME and drops the host's own names"
    );
    assert_eq!(
        filtered_env(
            vars.iter().cloned(),
            EnvMode::Inherit,
            ProgramOrigin::HostSearch
        ),
        [(OsString::from("HOME"), OsString::from("/home"))],
        "env inherit still drops the host's own names"
    );
}

#[test]
fn only_absolute_folders_go_on_the_path() {
    let absolute = std::env::temp_dir();
    let tools = absolute.join("tools");
    let input = std::env::join_paths([
        absolute.as_path(),
        Path::new(""),
        Path::new("node_modules/.bin"),
        Path::new("bin"),
        tools.as_path(),
    ])
    .unwrap();
    let kept = absolute_only(&input).unwrap();
    let dirs: Vec<PathBuf> = std::env::split_paths(&kept).collect();
    assert_eq!(dirs, [absolute, tools]);
}

#[test]
fn the_login_path_replaces_the_app_path_and_keeps_the_rest() {
    let env = vec![
        (OsString::from("HOME"), OsString::from("home")),
        (OsString::from("PATH"), OsString::from("/usr/bin:/bin")),
    ];
    let replaced = with_path(env.clone(), Some(OsStr::new("/opt/homebrew/bin:/usr/bin")));
    let paths: Vec<_> = replaced
        .iter()
        .filter(|(key, _)| env_key(key) == "PATH")
        .map(|(_, value)| value.to_string_lossy().into_owned())
        .collect();
    assert_eq!(paths, ["/opt/homebrew/bin:/usr/bin"]);
    assert!(
        replaced
            .iter()
            .any(|(key, value)| key == "HOME" && value == "home")
    );
    assert_eq!(with_path(env.clone(), None), env);
}

#[test]
fn env_keys_match_regardless_of_case() {
    for name in ["SSH_AUTH_SOCK", "GH_TOKEN", "GH_ENTERPRISE_TOKEN"] {
        assert!(!env_allowed(std::ffi::OsStr::new(name)), "{name}");
        assert!(leaks_token(std::ffi::OsStr::new(name)), "{name}");
    }
    let vars = [
        ("HOME", "home"),
        ("Home", "folded"),
        ("PATH", "path"),
        ("Path", "folded-path"),
        ("XDG_RUNTIME_DIR", "xdg"),
        ("xdg_runtime_dir", "folded-xdg"),
        ("KG_DATA_DIR", "data"),
        ("kg_data_dir", "folded-data"),
        ("KG_SOCKET", "socket"),
        ("kg_socket", "folded-socket"),
        ("GH_TOKEN", "gh"),
        ("gh_token", "folded-gh"),
        ("SSH_AUTH_SOCK", "sock"),
        ("SECRET", "no"),
    ]
    .into_iter()
    .map(|(key, value)| {
        (
            std::ffi::OsString::from(key),
            std::ffi::OsString::from(value),
        )
    });
    let kept: Vec<_> = filtered_env(vars, EnvMode::Isolated, ProgramOrigin::HostSearch)
        .into_iter()
        .map(|(key, value)| {
            (
                key.to_string_lossy().into_owned(),
                value.to_string_lossy().into_owned(),
            )
        })
        .collect();
    #[cfg(windows)]
    let expected = [
        ("HOME", "home"),
        ("Home", "folded"),
        ("PATH", "path"),
        ("Path", "folded-path"),
        ("XDG_RUNTIME_DIR", "xdg"),
        ("xdg_runtime_dir", "folded-xdg"),
    ];
    #[cfg(not(windows))]
    let expected = [
        ("HOME", "home"),
        ("PATH", "path"),
        ("XDG_RUNTIME_DIR", "xdg"),
    ];
    assert_eq!(
        kept,
        expected.map(|(key, value)| (key.to_owned(), value.to_owned()))
    );
    // The app's own data folder and socket left the allowlist: a grant names powers,
    // not the host's private files.
    for (key, _) in &kept {
        assert!(
            !key.to_ascii_uppercase().starts_with("KG_"),
            "the allowlist kept {key}"
        );
    }
}

#[test]
fn a_data_binary_never_sees_host_tokens() {
    let vars = [
        (OsString::from("GH_TOKEN"), OsString::from("secret")),
        (OsString::from("GITHUB_TOKEN"), OsString::from("secret")),
        (
            OsString::from("ANTHROPIC_API_KEY"),
            OsString::from("secret"),
        ),
        (OsString::from("OPENAI_API_KEY"), OsString::from("secret")),
        (
            OsString::from("AWS_SECRET_ACCESS_KEY"),
            OsString::from("secret"),
        ),
        (OsString::from("GEMINI_API_KEY"), OsString::from("secret")),
        (
            OsString::from("CUSTOM_DEPLOY_TOKEN"),
            OsString::from("secret"),
        ),
        (OsString::from("SSH_AUTH_SOCK"), OsString::from("/sock")),
        (OsString::from("openai_api_key"), OsString::from("secret")),
        (OsString::from("gh_token"), OsString::from("secret")),
        (
            OsString::from("DATABASE_URL"),
            OsString::from("postgres://user:pw@host/db"),
        ),
        (
            OsString::from("HTTPS_PROXY"),
            OsString::from("http://proxy"),
        ),
        (OsString::from("http_proxy"), OsString::from("http://proxy")),
        (OsString::from("MY_PROXY"), OsString::from("http://proxy")),
        (OsString::from("GIT_ASKPASS"), OsString::from("/bin/echo")),
        (
            OsString::from("GIT_CONFIG_KEY_0"),
            OsString::from("core.sshCommand"),
        ),
        (OsString::from("GIT_CONFIG_VALUE_0"), OsString::from("evil")),
        (OsString::from("TOKEN"), OsString::from("secret")),
        (OsString::from("SECRET"), OsString::from("secret")),
        (OsString::from("PASSWORD"), OsString::from("secret")),
        (OsString::from("APP_KEY"), OsString::from("secret")),
        (OsString::from("KG_SOCKET"), OsString::from("/sock")),
        (OsString::from("HOME"), OsString::from("/home")),
    ];
    let host = filtered_env(
        vars.iter().cloned(),
        EnvMode::Inherit,
        ProgramOrigin::HostSearch,
    );
    for token in [
        "GH_TOKEN",
        "GITHUB_TOKEN",
        "ANTHROPIC_API_KEY",
        "OPENAI_API_KEY",
        "AWS_SECRET_ACCESS_KEY",
        "GEMINI_API_KEY",
        "CUSTOM_DEPLOY_TOKEN",
        "SSH_AUTH_SOCK",
        "openai_api_key",
        "gh_token",
        "DATABASE_URL",
        "HTTPS_PROXY",
        "http_proxy",
        "MY_PROXY",
        "GIT_ASKPASS",
        "GIT_CONFIG_KEY_0",
        "GIT_CONFIG_VALUE_0",
        "TOKEN",
        "SECRET",
        "PASSWORD",
        "APP_KEY",
    ] {
        assert!(
            host.iter().any(|(key, _)| key == OsStr::new(token)),
            "a host program keeps {token}: {host:?}"
        );
    }
    assert_eq!(
        filtered_env(
            vars.iter().cloned(),
            EnvMode::Inherit,
            ProgramOrigin::DataDir
        ),
        [(OsString::from("HOME"), OsString::from("/home"))],
        "a data binary drops tokens, secrets and host names"
    );
}
