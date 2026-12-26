use std::path::Path;

use kg_domain::npm_adapter;
use serde_json::{Value, json};

use super::registry::{Candidate, pick_version, trusted_tarball};
use super::{
    AdapterState, DAY_MS, failed, preferred_version, prune_adapters, read_state, refresh_once,
    resolve, succeeded, write_state,
};
use crate::host::program::ProgramEnvironment;
use crate::thread::program::AdapterRun;

fn claude() -> kg_domain::NpmAdapter {
    npm_adapter("claude").unwrap()
}

fn release(integrity: &str, tarball: &str, deprecated: &Value) -> Value {
    json!({
        "deprecated": deprecated,
        "dist": {
            "integrity": integrity,
            "tarball": tarball,
        },
    })
}

fn sri(label: &str) -> String {
    let mut body: String = label
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '+' | '/'))
        .collect();
    body.truncate(86);
    body.extend(std::iter::repeat_n('A', 86 - body.len()));
    format!("sha512-{body}==")
}

fn good(version: &str) -> (String, Value) {
    let integrity = sri(version);
    let tarball = format!(
        "https://registry.npmjs.org/@agentclientprotocol/claude-agent-acp/-/claude-agent-acp-{version}.tgz"
    );
    (
        integrity.clone(),
        release(&integrity, &tarball, &Value::Null),
    )
}

fn registry(entries: &[(&str, Value)]) -> Vec<u8> {
    let versions: serde_json::Map<String, Value> = entries
        .iter()
        .map(|(version, entry)| ((*version).to_owned(), entry.clone()))
        .collect();
    serde_json::to_vec(&json!({ "name": "test", "versions": versions })).unwrap()
}

#[test]
fn adapter_ranges_parse_semver_and_pin_bounds() {
    let claude = claude();
    assert_eq!(claude.requirement(), ">=0.119.0 <1.0.0");
    for accepted in ["0.119.0", "0.120.0", "0.999.99"] {
        assert!(claude.accepts(accepted), "{accepted}");
    }
    for rejected in [
        "0.118.9",
        "1.0.0",
        "2.0.0",
        "0.120.0-beta.1",
        "0.120.0+build.1",
        "0.119",
        "nope",
        "",
    ] {
        assert!(!claude.accepts(rejected), "{rejected}");
    }
    let codex = npm_adapter("codex").unwrap();
    assert_eq!(codex.requirement(), ">=2.10.0 <3.0.0");
    assert!(codex.accepts("2.10.0"));
    assert!(codex.accepts("2.99.1"));
    assert!(!codex.accepts("2.9.9"));
    assert!(!codex.accepts("3.0.0"));
    assert_eq!(npm_adapter("opencode"), None);
}

#[test]
fn trusted_tarball_requires_the_package_path_without_userinfo() {
    let package = "@agentclientprotocol/claude-agent-acp";
    assert!(trusted_tarball(
        "https://registry.npmjs.org/@agentclientprotocol/claude-agent-acp/-/claude-agent-acp-0.120.0.tgz",
        package
    ));
    assert!(trusted_tarball(
        "https://registry.npmjs.org:443/@agentclientprotocol/claude-agent-acp/-/x.tgz",
        package
    ));
    for bad in [
        "https://user@registry.npmjs.org/@agentclientprotocol/claude-agent-acp/-/x.tgz",
        "https://user:pass@registry.npmjs.org/@agentclientprotocol/claude-agent-acp/-/x.tgz",
        "https://registry.npmjs.org/@other/pkg/-/x.tgz",
        "https://registry.npmjs.org/@agentclientprotocol/claude-agent-acp/-/../../@other/pkg/-/x.tgz",
        "http://registry.npmjs.org/@agentclientprotocol/claude-agent-acp/-/x.tgz",
        "https://registry.npmjs.org:8443/@agentclientprotocol/claude-agent-acp/-/x.tgz",
    ] {
        assert!(!trusted_tarball(bad, package), "{bad}");
    }
}

#[test]
fn bounded_range_filtering_excludes_prerelease_deprecated_broken_and_untrusted() {
    let (_, valid_120) = good("0.120.0");
    let (_, prerelease) = good("0.121.0-beta.1");
    let (_, new_major) = good("1.0.0");
    let (_, old_floor) = good("0.118.9");
    let missing_integrity = release(
        "",
        "https://registry.npmjs.org/@agentclientprotocol/claude-agent-acp/-/x.tgz",
        &Value::Null,
    );
    let sha1 = release(
        "sha1-bad",
        "https://registry.npmjs.org/@agentclientprotocol/claude-agent-acp/-/x.tgz",
        &Value::Null,
    );
    let short_integrity = release(
        &format!("sha512-{}", "A".repeat(86)),
        "https://registry.npmjs.org/@agentclientprotocol/claude-agent-acp/-/x.tgz",
        &Value::Null,
    );
    let evil_tarball = release(
        &sri("evil"),
        "https://evil.example/package.tgz",
        &Value::Null,
    );
    let insecure_tarball = release(
        &sri("insecure"),
        "http://registry.npmjs.org/package.tgz",
        &Value::Null,
    );
    let userinfo_tarball = release(
        &sri("userinfo"),
        "https://user@registry.npmjs.org/@agentclientprotocol/claude-agent-acp/-/x.tgz",
        &Value::Null,
    );
    let cross_package_tarball = release(
        &sri("cross"),
        "https://registry.npmjs.org/@other/pkg/-/x.tgz",
        &Value::Null,
    );
    let deprecated_text = release(
        &sri("deprecated-text"),
        "https://registry.npmjs.org/@agentclientprotocol/claude-agent-acp/-/x.tgz",
        &json!("use another version"),
    );
    let deprecated_bool = release(
        &sri("deprecated-bool"),
        "https://registry.npmjs.org/@agentclientprotocol/claude-agent-acp/-/x.tgz",
        &json!(true),
    );
    let entries = vec![
        ("0.118.9", old_floor),
        ("0.119.0", good("0.119.0").1),
        ("0.120.0", valid_120),
        ("0.121.0-beta.1", prerelease),
        ("0.122.0", deprecated_text),
        ("0.123.0", deprecated_bool),
        ("0.124.0", missing_integrity),
        ("0.125.0", sha1),
        ("0.126.0", evil_tarball),
        ("0.127.0", insecure_tarball),
        ("0.128.0", userinfo_tarball),
        ("0.129.0", cross_package_tarball),
        ("0.130.0", short_integrity),
        ("1.0.0", new_major),
    ];
    let document = registry(&entries);
    let picked = pick_version(&document, &claude(), &[]).unwrap();
    assert_eq!(
        picked,
        Candidate {
            version: "0.120.0".into(),
            integrity: sri("0.120.0"),
        }
    );
    let broken = vec!["0.120.0".to_owned()];
    let picked = pick_version(&document, &claude(), &broken).unwrap();
    assert_eq!(picked.version, "0.119.0");
    let higher = registry(&[
        ("0.119.0", good("0.119.0").1),
        ("0.120.0", good("0.120.0").1),
        ("0.128.0", good("0.128.0").1),
    ]);
    let highest = pick_version(&higher, &claude(), &[]).unwrap();
    assert_eq!(highest.version, "0.128.0");
    let skipped_broken = pick_version(&higher, &claude(), &["0.128.0".to_owned()]).unwrap();
    assert_eq!(skipped_broken.version, "0.120.0");
    assert!(pick_version(b"not json", &claude(), &[]).is_none());
    assert!(pick_version(&registry(&[]), &claude(), &[]).is_none());
}

fn run(data_dir: &Path, version: Option<&str>) -> AdapterRun {
    AdapterRun {
        stem: "claude".into(),
        adapter: claude(),
        data_dir: Some(data_dir.to_path_buf()),
        version: version.map(str::to_owned),
    }
}

#[test]
fn a_successful_handshake_promotes_the_active_version_to_lkg() {
    let dir = tempfile::tempdir().unwrap();
    succeeded(&run(dir.path(), Some("0.120.0")));
    let state = read_state(dir.path(), "claude");
    assert_eq!(state.lkg.as_deref(), Some("0.120.0"));
    assert_eq!(state.current, None);
    succeeded(&run(dir.path(), Some("0.121.0")));
    let state = read_state(dir.path(), "claude");
    assert_eq!(state.lkg.as_deref(), Some("0.121.0"));
    succeeded(&run(dir.path(), None));
    let state = read_state(dir.path(), "claude");
    assert_eq!(state.lkg.as_deref(), Some("0.121.0"));
}

#[test]
fn a_failed_upgraded_version_rolls_back_to_lkg_or_floor() {
    let dir = tempfile::tempdir().unwrap();
    let state = AdapterState {
        current: Some("0.120.0".into()),
        lkg: Some("0.119.0".into()),
        broken: Vec::new(),
        checked_at_ms: 42,
        integrity: Some("sha512-old".into()),
    };
    write_state(dir.path(), "claude", &state).unwrap();
    failed(&run(dir.path(), Some("0.120.0")));
    let state = read_state(dir.path(), "claude");
    assert_eq!(state.broken, vec!["0.120.0"]);
    assert_eq!(state.current.as_deref(), Some("0.119.0"));
    assert_eq!(state.lkg.as_deref(), Some("0.119.0"));
    assert_eq!(state.integrity, None);
    assert_eq!(state.checked_at_ms, 42);
    assert_eq!(
        preferred_version(&state, claude()).as_deref(),
        Some("0.119.0")
    );

    let dir = tempfile::tempdir().unwrap();
    let state = AdapterState {
        current: Some("0.120.0".into()),
        lkg: None,
        broken: Vec::new(),
        checked_at_ms: 0,
        integrity: Some("sha512-old".into()),
    };
    write_state(dir.path(), "claude", &state).unwrap();
    failed(&run(dir.path(), Some("0.120.0")));
    let state = read_state(dir.path(), "claude");
    assert_eq!(state.broken, vec!["0.120.0"]);
    assert_eq!(state.current.as_deref(), Some("0.119.0"));
    assert_eq!(state.lkg, None);
    assert_eq!(state.integrity, None);
    failed(&run(dir.path(), Some("0.119.0")));
    let state = read_state(dir.path(), "claude");
    assert_eq!(state.broken, vec!["0.120.0"]);
}

#[test]
fn lkg_failure_and_current_lkg_versions_are_not_marked_broken() {
    let dir = tempfile::tempdir().unwrap();
    write_state(
        dir.path(),
        "claude",
        &AdapterState {
            current: Some("0.119.0".into()),
            lkg: Some("0.119.0".into()),
            broken: Vec::new(),
            checked_at_ms: 0,
            integrity: None,
        },
    )
    .unwrap();
    failed(&run(dir.path(), Some("0.119.0")));
    let state = read_state(dir.path(), "claude");
    assert!(state.broken.is_empty());
    assert_eq!(state.current.as_deref(), Some("0.119.0"));

    let dir = tempfile::tempdir().unwrap();
    failed(&run(dir.path(), Some("0.119.0")));
    assert!(read_state(dir.path(), "claude").broken.is_empty());
}

#[test]
fn a_cached_upgrade_is_recorded_and_verified_before_daily_refresh() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let (_, valid_120) = good("0.120.0");
    let document = registry(&[("0.119.0", good("0.119.0").1), ("0.120.0", valid_120)]);
    let calls = std::cell::Cell::new(0);
    let environment = ProgramEnvironment {
        path: data.join("empty").into_os_string(),
        shell: String::new().into(),
    };
    std::fs::create_dir_all(data.join("empty")).unwrap();
    let fetched = |_adapter: kg_domain::NpmAdapter| {
        calls.set(calls.get() + 1);
        Ok(document.clone())
    };
    let now = 1_000_000;
    let picked = refresh_once(data, "claude", claude(), Some(&environment), now, fetched).unwrap();
    assert_eq!(picked.as_deref(), Some("0.120.0"));
    assert_eq!(calls.get(), 1);
    let state = read_state(data, "claude");
    assert_eq!(state.current.as_deref(), Some("0.120.0"));
    assert_eq!(state.integrity.as_deref(), Some(sri("0.120.0").as_str()));
    assert_eq!(state.checked_at_ms, now);

    let skipped = refresh_once(
        data,
        "claude",
        claude(),
        Some(&environment),
        now + DAY_MS - 1,
        |_| panic!("refresh ran before it was due"),
    )
    .unwrap();
    assert_eq!(skipped, None);

    let next = now + DAY_MS;
    let refreshed = refresh_once(data, "claude", claude(), Some(&environment), next, |_| {
        Ok(registry(&[("0.120.0", good("0.120.0").1)]))
    })
    .unwrap();
    assert_eq!(refreshed.as_deref(), Some("0.120.0"));
    assert_eq!(read_state(data, "claude").checked_at_ms, next);
}

#[test]
fn a_failed_refresh_keeps_the_previous_version_and_throttles_retries() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    write_state(
        data,
        "claude",
        &AdapterState {
            current: Some("0.119.0".into()),
            lkg: Some("0.119.0".into()),
            broken: Vec::new(),
            checked_at_ms: 0,
            integrity: Some(sri("0.119.0")),
        },
    )
    .unwrap();
    let error = refresh_once(
        data,
        "claude",
        claude(),
        None,
        50,
        |_| Err("offline".into()),
    )
    .unwrap_err();
    assert_eq!(error, "offline");
    let state = read_state(data, "claude");
    assert_eq!(state.current.as_deref(), Some("0.119.0"));
    assert_eq!(state.integrity.as_deref(), Some(sri("0.119.0").as_str()));
    assert_eq!(state.checked_at_ms, 50);
}

fn fake_executable(dir: &Path, name: &str) {
    std::fs::create_dir_all(dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, b"#!/bin/sh\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    #[cfg(windows)]
    {
        let _ = &path;
        std::fs::write(dir.join(format!("{name}.cmd")), b"@echo off\r\n").unwrap();
    }
}

#[test]
fn user_binary_and_managed_cache_launch_directly_without_npx() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let bin = dir.path().join("bin");
    fake_executable(&bin, "claude-agent-acp");
    let environment = ProgramEnvironment {
        path: bin.clone().into_os_string(),
        shell: String::new().into(),
    };
    let user = resolve("claude", claude(), Some(&environment), None, Some(&data)).unwrap();
    assert_eq!(
        user.path,
        bin.join(if cfg!(windows) {
            "claude-agent-acp.cmd"
        } else {
            "claude-agent-acp"
        })
    );
    assert!(user.version.is_none());
    assert!(user.args.is_empty());

    let empty = dir.path().join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    let environment = ProgramEnvironment {
        path: empty.into_os_string(),
        shell: String::new().into(),
    };
    write_state(
        &data,
        "claude",
        &AdapterState {
            current: Some("0.120.0".into()),
            lkg: Some("0.119.0".into()),
            broken: Vec::new(),
            checked_at_ms: 0,
            integrity: Some("sha512-0.120.0".into()),
        },
    )
    .unwrap();
    let managed_dir = data
        .join("adapters")
        .join("claude")
        .join("versions")
        .join("0.120.0")
        .join("node_modules")
        .join(".bin");
    fake_executable(&managed_dir, "claude-agent-acp");
    let managed = managed_dir.join(if cfg!(windows) {
        "claude-agent-acp.cmd"
    } else {
        "claude-agent-acp"
    });
    let direct = resolve("claude", claude(), Some(&environment), None, Some(&data)).unwrap();
    assert_eq!(direct.path, managed);
    assert_eq!(direct.version.as_deref(), Some("0.120.0"));
    assert!(direct.args.is_empty());
}

fn version(data: &Path, stem: &str, version: &str) -> std::path::PathBuf {
    let dir = data
        .join("adapters")
        .join(stem)
        .join("versions")
        .join(version);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn adapter_state(current: Option<&str>, lkg: Option<&str>) -> AdapterState {
    AdapterState {
        current: current.map(str::to_owned),
        lkg: lkg.map(str::to_owned),
        ..Default::default()
    }
}

#[test]
fn prune_removes_unnamed_versions_and_staging_folders() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    write_state(data, "claude", &adapter_state(Some("0.119.2"), None)).unwrap();
    let current = version(data, "claude", "0.119.2");
    let old = version(data, "claude", "0.119.0");
    let staging = version(data, "claude", ".staging-leftover");
    prune_adapters(data);
    assert!(current.is_dir(), "the current version stays");
    assert!(!old.exists(), "an unnamed version is removed");
    assert!(!staging.exists(), "a leftover staging folder is removed");
}

#[test]
fn prune_keeps_current_and_lkg_versions() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    write_state(
        data,
        "claude",
        &adapter_state(Some("0.119.2"), Some("0.119.0")),
    )
    .unwrap();
    let current = version(data, "claude", "0.119.2");
    let lkg = version(data, "claude", "0.119.0");
    let old = version(data, "claude", "0.118.0");
    prune_adapters(data);
    assert!(current.is_dir(), "the current version stays");
    assert!(lkg.is_dir(), "the lkg version stays");
    assert!(!old.exists(), "an unnamed version is removed");
}

#[test]
fn prune_deletes_nothing_without_parseable_state() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    write_state(data, "claude", &adapter_state(Some("0.119.2"), None)).unwrap();
    let unnamed = version(data, "claude", "0.118.0");
    let missing = version(data, "codex", "2.9.0");
    let broken = version(data, "opencode", "1.0.0");
    let state = data.join("adapters").join("opencode").join("state.json");
    std::fs::write(state, b"{ not json").unwrap();
    prune_adapters(data);
    assert!(!unnamed.exists(), "a stem with state is pruned");
    assert!(missing.is_dir(), "missing state deletes nothing");
    assert!(broken.is_dir(), "broken state deletes nothing");
}

#[cfg(unix)]
#[test]
fn prune_keeps_a_symlink_target() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    write_state(data, "claude", &adapter_state(Some("0.119.2"), None)).unwrap();
    let unnamed = version(data, "claude", "0.118.0");
    let target = dir.path().join("target");
    std::fs::create_dir_all(&target).unwrap();
    std::fs::write(target.join("keep.txt"), b"keep").unwrap();
    let link = data
        .join("adapters")
        .join("claude")
        .join("versions")
        .join("0.117.0");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    prune_adapters(data);
    assert!(!unnamed.exists(), "an unnamed version is removed");
    assert!(link.is_symlink(), "the version symlink stays");
    assert!(target.join("keep.txt").is_file(), "a symlink target stays");
}

#[cfg(unix)]
#[test]
fn prune_does_not_follow_a_linked_adapters_folder() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let target = dir.path().join("target-adapters");
    std::fs::create_dir_all(&target).unwrap();
    let link = data.join("adapters");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    write_state(data, "claude", &adapter_state(Some("0.119.2"), None)).unwrap();
    let unnamed = version(data, "claude", "0.118.0");
    prune_adapters(data);
    assert!(link.is_symlink(), "the adapters symlink stays");
    assert!(unnamed.is_dir(), "a linked adapters folder deletes nothing");
}

#[cfg(unix)]
#[test]
fn prune_does_not_follow_a_linked_versions_folder() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    write_state(data, "claude", &adapter_state(Some("0.119.2"), None)).unwrap();
    let target = dir.path().join("target-versions");
    std::fs::create_dir_all(&target).unwrap();
    let link = data.join("adapters").join("claude").join("versions");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    let unnamed = version(data, "claude", "0.118.0");
    prune_adapters(data);
    assert!(link.is_symlink(), "the versions symlink stays");
    assert!(unnamed.is_dir(), "a linked versions folder deletes nothing");
}

#[test]
fn npx_uses_current_then_lkg_then_floor() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let bin = dir.path().join("bin");
    fake_executable(&bin, "npx");
    let environment = ProgramEnvironment {
        path: bin.clone().into_os_string(),
        shell: String::new().into(),
    };
    let floor = resolve("claude", claude(), Some(&environment), None, Some(&data)).unwrap();
    assert_eq!(floor.version.as_deref(), Some("0.119.0"));
    assert_eq!(
        floor.args,
        vec![
            std::ffi::OsString::from("-y"),
            std::ffi::OsString::from("@agentclientprotocol/claude-agent-acp@0.119.0"),
        ]
    );

    write_state(
        &data,
        "claude",
        &AdapterState {
            current: Some("0.120.0".into()),
            lkg: Some("0.119.0".into()),
            broken: Vec::new(),
            checked_at_ms: 0,
            integrity: None,
        },
    )
    .unwrap();
    let current = resolve("claude", claude(), Some(&environment), None, Some(&data)).unwrap();
    assert_eq!(current.version.as_deref(), Some("0.120.0"));
    assert_eq!(
        current.args[1],
        "@agentclientprotocol/claude-agent-acp@0.120.0"
    );

    write_state(
        &data,
        "claude",
        &AdapterState {
            current: Some("0.120.0".into()),
            lkg: Some("0.121.0".into()),
            broken: vec!["0.120.0".into()],
            checked_at_ms: 0,
            integrity: None,
        },
    )
    .unwrap();
    let lkg = resolve("claude", claude(), Some(&environment), None, Some(&data)).unwrap();
    assert_eq!(lkg.version.as_deref(), Some("0.121.0"));
    assert_eq!(lkg.args[1], "@agentclientprotocol/claude-agent-acp@0.121.0");
}
