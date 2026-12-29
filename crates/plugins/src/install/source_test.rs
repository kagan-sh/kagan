use super::*;

#[test]
fn clone_refuses_the_cleartext_git_protocol() {
    let dir = tempfile::tempdir().unwrap();
    let (_keep, stop) = async_channel::bounded(1);
    let error = clone("git://127.0.0.1:1/repo", "main", dir.path(), &stop).unwrap_err();
    assert!(
        error.to_string().contains("not allowed"),
        "git protocol was allowed: {error}"
    );
}

fn setting(command: &Command, key: &str) -> Option<String> {
    command
        .get_envs()
        .find(|(name, _)| *name == OsStr::new(key))
        .and_then(|(_, value)| value)
        .map(|value| value.to_string_lossy().into_owned())
}

#[test]
fn git_runs_without_cleartext_protocols_hooks_or_lfs() {
    let command = git_program();
    let args: Vec<String> = command
        .get_args()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    #[cfg(windows)]
    let hooks_path = "core.hooksPath=NUL";
    #[cfg(not(windows))]
    let hooks_path = "core.hooksPath=/dev/null";
    for wanted in [
        "core.fsmonitor=false",
        "protocol.ext.allow=never",
        hooks_path,
        "filter.lfs.smudge=",
        "filter.lfs.process=",
        "filter.lfs.clean=",
        "filter.lfs.required=false",
        "submodule.recurse=false",
        "core.symlinks=false",
    ] {
        assert!(
            args.windows(2)
                .any(|pair| pair[0] == "-c" && pair[1] == wanted),
            "missing git config {wanted}: {args:?}"
        );
    }
    assert_eq!(
        setting(&command, "GIT_ALLOW_PROTOCOL").as_deref(),
        Some("https:ssh")
    );
    assert_eq!(
        setting(&command, "GIT_TERMINAL_PROMPT").as_deref(),
        Some("0")
    );
    assert_eq!(
        setting(&command, "GIT_LFS_SKIP_SMUDGE").as_deref(),
        Some("1")
    );
}

#[test]
fn remote_rules_skip_host_checks_when_a_proxy_is_set() {
    let mut checked = Vec::new();
    let mut unreachable = |url: &str, _: Duration, proxy: bool| {
        checked.push((url.to_owned(), proxy));
        if proxy {
            Ok(())
        } else {
            Err(OpError::Failed("could not reach host".into()))
        }
    };
    let https = "https://127.0.0.1/repo";
    assert!(decide_remote(https, false, false, &mut unreachable).is_err());
    assert!(decide_remote(https, true, false, &mut unreachable).is_ok());
    assert_eq!(
        checked,
        [(https.to_owned(), false), (https.to_owned(), true),]
    );
}

#[test]
fn ssh_connect_timeout_applies_only_until_a_command_is_configured() {
    let never = |_: &str, _: Duration, _: bool| panic!("an ssh address has no host check");
    for url in ["ssh://example.test/repo", "git@example.test:owner/repo"] {
        assert!(is_ssh_url(url), "{url}");
        assert!(decide_remote(url, false, false, never).unwrap());
        assert!(!decide_remote(url, false, true, never).unwrap());
    }
    for url in ["https://example.test/repo", "file:///tmp/repo"] {
        assert!(!is_ssh_url(url), "{url}");
    }
}
