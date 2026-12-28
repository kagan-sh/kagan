use std::sync::OnceLock;

use gpui::{AnyElement, App, Context, IntoElement as _, ParentElement as _, Styled as _, div, px};
use kg_kit::component::{ActiveTheme as _, h_flex};
use kg_plugins::PluginHost;
use serde::Deserialize;

use super::Kagan;
use super::row::{Group, Row, group as row_group, row};
use crate::design::{self, SpaceScale as _};
use crate::theme::{SpaceStep, TypeScale as _, space};

#[derive(Deserialize)]
pub(super) struct Suggested {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) description: String,
    pub(super) source: String,
    #[serde(default)]
    pub(super) plugin: Option<String>,
    pub(super) kagan: String,
}

#[derive(Deserialize)]
struct Shipped {
    plugins: Vec<Suggested>,
}

pub(super) fn list() -> &'static [Suggested] {
    static LIST: OnceLock<Vec<Suggested>> = OnceLock::new();
    LIST.get_or_init(|| {
        serde_json::from_str::<Shipped>(include_str!("suggested_plugins.json"))
            .map_or_default(|shipped| shipped.plugins)
    })
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Install {
    Ready,
    Needs(String),
}

pub(super) fn install_state(minimum: &str, running: &str) -> Install {
    match kg_plugins::kagan_at_least(minimum, running) {
        Some(true) => Install::Ready,
        _ => Install::Needs(minimum.to_owned()),
    }
}

// Shown only while no plugin index is added, and only for plugins not installed yet.
pub(super) fn group(cx: &mut Context<Kagan>) -> Option<Group> {
    let host = PluginHost::try_global(cx)?;
    let host = host.read(cx);
    if !host.indexes().ok()?.is_empty() {
        return None;
    }
    let installed: Vec<String> = host
        .status()
        .iter()
        .map(|status| status.id.to_string())
        .collect();
    let rows: Vec<Row> = list()
        .iter()
        .filter(|suggested| !installed.contains(&suggested.id))
        .map(|suggested| {
            let state = install_state(&suggested.kagan, kg_plugins::KAGAN_VERSION);
            Row {
                mark: Some(plugin_mark(cx)),
                ..row(
                    &suggested.id,
                    &suggested.name,
                    &suggested.description,
                    install_control(suggested, &state, cx),
                )
            }
        })
        .collect();
    if rows.is_empty() {
        return None;
    }
    Some(row_group("suggested", "Suggested plugins", rows))
}

pub(in crate::kagan) fn plugin_mark(cx: &App) -> AnyElement {
    let size = px(space(SpaceStep::Lg, cx));
    div()
        .w(size)
        .h(size)
        .text_color(cx.theme().muted_foreground)
        .child(kg_kit::component::Icon::new(kg_kit::icons::IconName::Puzzle).size(size))
        .into_any_element()
}

fn install_control(suggested: &Suggested, state: &Install, cx: &mut Context<Kagan>) -> AnyElement {
    let source = suggested.source.clone();
    let plugin = suggested.plugin.clone();
    let mut button =
        design::Button::quiet(format!("suggested-install-{}", suggested.id), "Install").on_click(
            cx.listener(move |this, _, _, cx| {
                crate::kagan::person::with_person_action(|action| {
                    this.install_source(source.clone(), plugin.clone(), action, cx);
                });
            }),
        );
    if let Install::Needs(minimum) = state {
        button = button.disabled(format!("Needs kagan {minimum} or later"));
    }
    let mut line = h_flex().gap_sm(cx).items_center();
    if let Install::Needs(minimum) = state {
        line = line.child(
            div()
                .type_caption(cx)
                .text_color(cx.theme().muted_foreground)
                .child(format!("Needs kagan {minimum} or later")),
        );
    }
    line.child(button).into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{Install, Suggested, install_state, list};

    #[test]
    fn a_suggested_plugin_may_name_a_subfolder_to_install() {
        let omitted: Suggested = serde_json::from_str(
            r#"{
                "id": "dev.kagan.kanban",
                "name": "Kanban",
                "description": "A ticket board over kagan threads.",
                "source": "git:https://github.com/kagan-sh/plugins@v1",
                "kagan": "0.27.0"
            }"#,
        )
        .unwrap();
        assert_eq!(omitted.plugin, None);
        let set: Suggested = serde_json::from_str(
            r#"{
                "id": "dev.kagan.kanban",
                "name": "Kanban",
                "description": "A ticket board over kagan threads.",
                "source": "git:https://github.com/kagan-sh/plugins@v1",
                "plugin": "plugins/kanban",
                "kagan": "0.27.0"
            }"#,
        )
        .unwrap();
        assert_eq!(set.plugin.as_deref(), Some("plugins/kanban"));
    }

    #[test]
    fn a_build_that_meets_the_minimum_can_install() {
        assert_eq!(install_state("0.1.3", "0.9.0"), Install::Ready);
        assert_eq!(install_state("0.1.3", "0.1.3"), Install::Ready);
    }

    #[test]
    fn a_build_below_the_minimum_shows_what_it_needs() {
        assert_eq!(
            install_state("0.1.3", "0.1.0"),
            Install::Needs("0.1.3".into())
        );
    }

    #[test]
    fn the_shipped_list_has_six_plugins_with_readable_minimums() {
        let plugins = list();
        assert_eq!(plugins.len(), 6);
        for plugin in plugins {
            assert!(plugin.id.starts_with("dev.kagan."), "{}", plugin.id);
            assert!(
                kg_plugins::kagan_at_least(&plugin.kagan, "0.0.0").is_some(),
                "{}: {}",
                plugin.id,
                plugin.kagan
            );
            assert_eq!(
                kg_plugins::kagan_at_least(kg_plugins::WEB_UI_SINCE, &plugin.kagan),
                Some(true),
                "{} needs kagan {} or later, newer than {}",
                plugin.id,
                plugin.kagan,
                kg_plugins::WEB_UI_SINCE
            );
        }
    }

    #[test]
    fn every_pin_is_a_full_commit_or_a_release_tag() {
        for plugin in list() {
            let (address, pin) = plugin
                .source
                .rsplit_once('@')
                .unwrap_or_else(|| panic!("{}: no pin", plugin.id));
            assert!(
                address.starts_with("git:https://github.com/kagan-sh/"),
                "{}",
                plugin.source
            );
            assert!(
                is_commit(pin) || is_release_tag(pin),
                "{}: {pin}",
                plugin.id
            );
        }
    }

    fn is_commit(pin: &str) -> bool {
        pin.len() == 40 && pin.bytes().all(|byte| byte.is_ascii_hexdigit())
    }

    fn is_release_tag(pin: &str) -> bool {
        let Some(version) = pin.strip_prefix('v') else {
            return false;
        };
        let parts: Vec<&str> = version.split('.').collect();
        parts.len() == 3
            && parts
                .iter()
                .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
    }
}
