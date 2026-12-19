use std::time::Duration;

use gpui::{AnyWindowHandle, App, AsyncApp, Entity};
use kg_core::Workspace;
use kg_domain::{OpError, PluginId};

use super::native::Pages;
use crate::kagan::browser::chrome;

const WAIT: Duration = Duration::from_secs(10);
const REMOTE_PAGE: &str =
    "a page loaded from a web address is snapshot-only; actions do not drive it";
const PREVIEW_ONLY: &str =
    "web panel actions are allowed only in a plugin preview window; snapshot works in any window";

enum Target {
    View(Entity<kg_webview::WebView>),
    #[cfg(test)]
    Fake,
}

fn held<'a>(
    plugin: &PluginId,
    panel: &str,
    cx: &'a App,
) -> Option<&'a crate::web_page::Held<String, super::native::SlotMeta>> {
    cx.try_global::<Pages>()?
        .pages
        .iter()
        .find(|page| page.meta.plugin == *plugin && page.meta.panel == panel)
}

pub(crate) fn panels(cx: &App) -> Vec<(String, PluginId, String)> {
    cx.try_global::<Pages>().map_or_default(|pages| {
        pages
            .pages
            .iter()
            .map(|page| {
                (
                    super::node_id(&page.key),
                    page.meta.plugin.clone(),
                    page.meta.panel.clone(),
                )
            })
            .collect()
    })
}

pub(crate) fn panel_for_node(node: &str, cx: &App) -> Option<(PluginId, String)> {
    panels(cx)
        .into_iter()
        .find(|(id, _, _)| id == node)
        .map(|(_, plugin, panel)| (plugin, panel))
}

#[cfg(test)]
fn has_fake(plugin: &PluginId, panel: &str) -> bool {
    super::tests::fake_known(plugin, panel)
}

#[cfg(not(test))]
fn has_fake(_plugin: &PluginId, _panel: &str) -> bool {
    false
}

pub(crate) fn has_page(plugin: &PluginId, panel: &str, cx: &App) -> bool {
    held(plugin, panel, cx)
        .is_some_and(|page| has_fake(plugin, panel) || page.state.view().is_some())
}

pub(super) fn own_origin(plugin: &PluginId, url: &str) -> bool {
    url.is_empty() || crate::web::allows_navigation(&plugin.0, url)
}

fn is_remote(plugin: &PluginId, url: &str) -> bool {
    !own_origin(plugin, url)
}

fn page_url(plugin: &PluginId, panel: &str, cx: &App) -> Option<String> {
    #[cfg(test)]
    if super::tests::fake_known(plugin, panel) {
        return Some(super::tests::fake_url(plugin, panel));
    }
    let page = held(plugin, panel, cx)?;
    page.state.view().map(|view| view.read(cx).url())
}

pub(crate) async fn snapshot(
    plugin: &PluginId,
    panel: &str,
    script: &str,
    handle: AnyWindowHandle,
    cx: &mut AsyncApp,
) -> Result<String, OpError> {
    evaluate(plugin, panel, script, handle, cx).await
}

pub(crate) async fn action(
    plugin: &PluginId,
    panel: &str,
    script: &str,
    handle: AnyWindowHandle,
    cx: &mut AsyncApp,
) -> Result<String, OpError> {
    cx.update(|cx| {
        if held(plugin, panel, cx).is_none() {
            return Err(OpError::NotFound(
                "the web panel is not open; open it with kg surface open".into(),
            ));
        }
        if page_url(plugin, panel, cx)
            .as_deref()
            .is_some_and(|url| is_remote(plugin, url))
        {
            return Err(OpError::Invalid(REMOTE_PAGE.into()));
        }
        if !Workspace::global(cx).read(cx).is_preview() {
            return Err(OpError::Invalid(PREVIEW_ONLY.into()));
        }
        Ok(())
    })?;
    evaluate(plugin, panel, script, handle, cx).await
}

async fn evaluate(
    plugin: &PluginId,
    panel: &str,
    script: &str,
    handle: AnyWindowHandle,
    cx: &mut AsyncApp,
) -> Result<String, OpError> {
    let target = cx.update(|cx| {
        let Some(page) = held(plugin, panel, cx) else {
            return Err(OpError::NotFound(
                "the web panel is not open; open it with kg surface open".into(),
            ));
        };
        #[cfg(test)]
        if super::tests::fake_known(plugin, panel) {
            return Ok(Target::Fake);
        }
        page.state.view_cloned().map(Target::View).ok_or_else(|| {
            OpError::Failed(
                page.state
                    .note()
                    .map_or_else(|| "the web panel has no page".into(), str::to_owned),
            )
        })
    })?;
    match target {
        Target::View(view) => chrome::evaluate_view(&view, script, handle, WAIT, cx).await,
        #[cfg(test)]
        Target::Fake => {
            if let Some(hold) = super::tests::take_hold(plugin, panel) {
                let _ = hold.entered.try_send(());
                let _ = hold.release.recv().await;
            }
            Ok(super::tests::fake_reply(plugin, panel, script))
        }
    }
}
