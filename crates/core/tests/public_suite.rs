#![expect(
    clippy::disallowed_types,
    clippy::unwrap_used,
    reason = "integration tests spawn fixture programs and stop at the first broken step"
)]

#[expect(
    clippy::single_component_path_imports,
    reason = "common/*.rs resolves super::kg_core in both unit and integration tests"
)]
pub(crate) use kg_core;
use std::path::Path;

mod tests {
    pub(crate) use kg_core::test_support;
}

mod common;
#[cfg(unix)]
#[path = "common/process.rs"]
mod process_common;
#[path = "common/public.rs"]
mod public_common;
#[path = "common/suite.rs"]
mod suite_common;

use common::{Fixture, expect_thread, git_in, op, program, wait_for_status};
use kg_domain::{Plugin, PluginId};
#[cfg(unix)]
use process_common::{script, started};
#[cfg(unix)]
use public_common::install_plugin;
use public_common::{idle_thread, wait_saved};
use serde_json::json;
use suite_common::diff_paths;

#[path = "public/attention.rs"]
mod attention;
#[cfg(unix)]
#[path = "public/details.rs"]
mod details;
#[path = "public/diagnostics.rs"]
mod diagnostics;
#[path = "public/diff.rs"]
mod diff;
#[path = "public/domain.rs"]
mod domain;
#[path = "public/preview.rs"]
mod preview;
#[path = "public/search.rs"]
mod search;
#[path = "public/settings.rs"]
mod settings;
#[path = "public/skill.rs"]
mod skill;
#[path = "public/skill_names.rs"]
mod skill_names;

fn plant_secret_plugins(store: &mut kg_store::Store, root: &Path) {
    store
        .insert_plugin(&plugin(
            "demo-plugin",
            &root.join("pw-root-9f3a"),
            "git:https://dev:pw-userinfo-9f3a@example.com/repo.git?token=pw-query-9f3a@main",
            Some("a1b2c3d"),
            "pw-approved-9f3a",
        ))
        .unwrap();
    store
        .insert_plugin(&plugin(
            "plain-plugin",
            &root.join("plain-root"),
            "/tmp/pw-path-9f3a/plugin",
            None,
            "",
        ))
        .unwrap();
    store
        .insert_plugin(&plugin(
            "scp-plugin",
            &root.join("scp-root"),
            "git:alice:pw-scp-9f3a@github.com:org/repo@v1",
            Some("pw-commit-9f3a"),
            "",
        ))
        .unwrap();
    store
        .insert_plugin(&plugin(
            "ref-plugin",
            &root.join("ref-root"),
            "git:https://github.com/org/repo.git@main?token=pw-refq-9f3a",
            None,
            "",
        ))
        .unwrap();
}

fn assert_diagnostics_keeps_secrets_out(text: &str) {
    for secret in [
        "pw-userinfo-9f3a",
        "pw-query-9f3a",
        "pw-title-9f3a",
        "pw-titleq-9f3a",
        "pw-end-9f3a",
        "pw-endq-9f3a",
        "pw-log-9f3a",
        "pw-error-9f3a",
        "pw-debug-9f3a",
        "pw-info-9f3a",
        "pw-raw-9f3a",
        "pw-second-9f3a",
        "pw-scp-9f3a",
        "pw-refq-9f3a",
        "pw-path-9f3a",
        "pw-commit-9f3a",
        "pw-root-9f3a",
        "pw-approved-9f3a",
        "pw-replay-9f3a",
        "kept-prose-9f3a",
        "github.com",
        "example.com",
    ] {
        assert!(!text.contains(secret), "{secret} leaked:\n{text}");
    }
    assert!(text.contains("thr_secret idle"), "{text}");
    assert!(text.contains("end: Failed."), "{text}");
    assert!(text.contains("kind=git"), "{text}");
    assert!(text.contains("kind=path"), "{text}");
    assert!(text.contains("version=a1b2c3d"), "{text}");
    assert!(text.contains("version=unknown"), "{text}");
    assert!(text.contains("version=none"), "{text}");
    assert!(text.contains("log: not read, no plugin host"), "{text}");
    assert!(
        text.contains("screen: not kept, outside the geometry or 4 MiB bound"),
        "{text}"
    );
    assert!(!text.contains("larger than"), "{text}");
    assert!(!text.contains("no credentials"), "{text}");
    assert!(
        text.contains("Titles, end text, plugin sources, and plugin log messages are omitted."),
        "{text}"
    );
    assert!(!text.contains("removed"), "{text}");
}

pub(crate) fn commit(path: &Path, args: &[&str]) {
    let mut full = vec!["-c", "user.name=Test", "-c", "user.email=test@example.test"];
    full.extend_from_slice(args);
    git_in(path, &full);
}

pub(crate) fn plugin(
    id: &str,
    root: &Path,
    source: &str,
    commit: Option<&str>,
    approved: &str,
) -> Plugin {
    Plugin {
        id: PluginId(id.into()),
        root: root.to_path_buf(),
        source: source.into(),
        commit: commit.map(str::to_owned),
        enabled: true,
        approved: if approved.is_empty() {
            json!({})
        } else {
            json!({ "marker": approved })
        },
        skills: Vec::new(),
        error: None,
        note: None,
    }
}
