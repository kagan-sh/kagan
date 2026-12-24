mod agy;
mod answer;
pub(crate) mod cache;
mod claude;
mod codex;
mod http;

pub(crate) use cache::Cache;

#[cfg(any(test, feature = "test"))]
use std::time::Duration;

use gpui::{AsyncApp, WeakEntity};
use kg_domain::{OpResult, UsageOp, UsageView, prefs};

use crate::host::database::{Database, Result};
use crate::workspace::clock::closed;
use crate::workspace::core::Workspace;
use cache::read;

#[cfg(any(test, feature = "test"))]
pub fn use_codex_source(
    cx: &mut gpui::App,
    codex_home: Option<std::path::PathBuf>,
    codex_url: String,
) {
    let workspace = Workspace::global(cx);
    workspace.update(cx, |workspace, _| {
        workspace.usage.use_source(codex_home, codex_url);
    });
}

/// Where the Claude Code CLI is searched for: a PATH, or `None` for no PATH.
#[cfg(any(test, feature = "test"))]
pub fn use_claude_path(cx: &mut gpui::App, path: Option<std::ffi::OsString>) {
    let workspace = Workspace::global(cx);
    workspace.update(cx, |workspace, _| workspace.usage.use_claude_path(path));
}

#[cfg(any(test, feature = "test"))]
pub fn use_claude_timeout(cx: &mut gpui::App, timeout: Duration) {
    let workspace = Workspace::global(cx);
    workspace.update(cx, |workspace, _| {
        workspace.usage.use_claude_timeout(timeout);
    });
}

#[cfg(any(test, feature = "test"))]
pub fn use_codex_timeout(cx: &mut gpui::App, timeout: Duration) {
    let workspace = Workspace::global(cx);
    workspace.update(cx, |workspace, _| workspace.usage.use_timeout(timeout));
}

#[cfg(any(test, feature = "test"))]
pub fn use_agy_path(
    cx: &mut gpui::App,
    path: Option<std::ffi::OsString>,
    home: Option<std::path::PathBuf>,
) {
    let workspace = Workspace::global(cx);
    workspace.update(cx, |workspace, _| workspace.usage.use_agy_path(path, home));
}

#[cfg(any(test, feature = "test"))]
pub fn use_agy_timeout(cx: &mut gpui::App, timeout: Duration) {
    let workspace = Workspace::global(cx);
    workspace.update(cx, |workspace, _| workspace.usage.use_agy_timeout(timeout));
}

#[cfg(any(test, feature = "test"))]
pub fn advance_usage_clock(cx: &mut gpui::App, by: Duration) {
    let workspace = Workspace::global(cx);
    workspace.update(cx, |workspace, _| workspace.usage.advance(by));
}

async fn enabled(database: &Database) -> bool {
    database
        .call(|store| store.setting(prefs::USAGE_LIMITS))
        .await
        .ok()
        .flatten()
        .and_then(|value| value.as_bool())
        .unwrap_or(prefs::USAGE_LIMITS_DEFAULT)
}

pub(crate) async fn run(
    this: &WeakEntity<Workspace>,
    database: &Database,
    op: UsageOp,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    if !enabled(database).await {
        this.update(cx, |workspace, _| workspace.usage.clear())
            .map_err(closed)?;
        return Ok(OpResult::Usage(UsageView {
            enabled: false,
            accounts: Vec::new(),
        }));
    }
    let (asks, sources, started, runtime) = this
        .update(cx, |workspace, _| {
            let now = workspace.usage.now();
            (
                workspace.usage.plan(op, now),
                workspace.usage.sources.clone(),
                now,
                workspace.runtime.clone(),
            )
        })
        .map_err(closed)?;
    let now = kg_domain::unix_now();
    let reads: Vec<_> = asks
        .into_iter()
        .map(|provider| {
            let sources = sources.clone();
            let task = runtime.spawn(async move {
                crate::blocking::off_thread(move || read(provider, &sources, now)).await
            });
            (provider, task)
        })
        .collect();
    for (provider, task) in reads {
        let answer = task.await;
        this.update(cx, |workspace, _| {
            workspace.usage.apply(provider, answer, started);
        })
        .map_err(closed)?;
    }
    let accounts = this
        .update(cx, |workspace, _| workspace.usage.accounts())
        .map_err(closed)?;
    Ok(OpResult::Usage(UsageView {
        enabled: true,
        accounts,
    }))
}
