use gpui::{App, Context, Window};
use kg_domain::PluginId;
#[cfg(feature = "desktop")]
use kg_plugins::{PluginHost, Setting};

use super::Kagan;
use super::appearance::{density_row, mode_group, terminal_size, theme_group};
use super::fonts::{FontKind, font_row};
#[cfg(feature = "desktop")]
use super::general::PLUGIN_STATUS_FLAG;
use super::general::{
    CHAT_LINKS_FLAG, COPY_ON_SELECT_FLAG, TERMINAL_LINKS_FLAG, agents, branch_group, environment,
    flag_row, program_group, setup_guide_group,
};
#[cfg(feature = "desktop")]
use super::installed;
#[cfg(feature = "desktop")]
use super::plugins;
use super::row::{Group, group};
use crate::kagan::settings::nav::state::Category;

pub(super) fn groups(kagan: &Kagan, window: &mut Window, cx: &mut Context<Kagan>) -> Vec<Group> {
    let plugin_sections: Vec<Category> = plugin_entries(cx)
        .into_iter()
        .map(|(id, _)| Category::Plugin(id))
        .collect();
    let sections = [
        Category::General,
        Category::Appearance,
        Category::Keyboard,
        Category::Installed,
        Category::Updates,
        Category::Remote,
    ]
    .into_iter()
    .chain(plugin_sections);
    let mut out = Vec::new();
    for section in sections {
        out.extend(section_groups(&section, kagan, window, cx));
    }
    headed(out)
}

fn appearance_group(kagan: &Kagan, window: &mut Window, cx: &mut Context<Kagan>) -> Group {
    let mut appearance = theme_group(window, cx);
    appearance.key = "appearance".into();
    appearance.title = "Appearance".into();
    appearance.rows.extend(mode_group(window, cx).rows);
    appearance.rows.push(density_row(window, cx));
    appearance.rows.push(super::layout::preset_row(window, cx));
    appearance
        .rows
        .push(font_row(FontKind::Ui, &kagan.settings.ui_font, window, cx));
    appearance.rows.push(font_row(
        FontKind::Terminal,
        &kagan.settings.terminal_font,
        window,
        cx,
    ));
    appearance.rows.push(terminal_size(kagan, cx));
    appearance
}

// A section with one group needs no heading: the section name already says it. A group that names
// itself before the pass keeps its heading, because that name is not the section's. A group with
// no name of its own, such as the Keyboard page's note when a filter hides every key, has none.
fn headed(mut out: Vec<Group>) -> Vec<Group> {
    for index in 0..out.len() {
        let section = out[index].section.clone();
        let groups = out.iter().filter(|group| group.section == section).count();
        out[index].headed = !out[index].title.is_empty() && (out[index].headed || groups > 1);
    }
    out
}

fn section_groups(
    section: &Category,
    kagan: &Kagan,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) -> Vec<Group> {
    let prefs = kagan.prefs.read(cx);
    let (agent, notify) = (prefs.agent_integration, prefs.notify);
    let (confirm_archive, plugin_status) = (prefs.confirm_archive, prefs.plugin_status);
    let (copy_on_select, links_in_tab) = (prefs.copy_on_select, prefs.links_in_tab);
    let chat_links_in_tab = prefs.chat_links_in_browser;
    let mut out = match section {
        Category::General => {
            let mut out = vec![
                agents(kagan, agent, notify, confirm_archive, window, cx),
                super::general::archived_group(kagan, window, cx),
                branch_group(kagan, window, cx),
                group(
                    "terminal",
                    "Terminal",
                    vec![flag_row(COPY_ON_SELECT_FLAG, copy_on_select, window, cx)],
                ),
                group(
                    "links",
                    "Links",
                    vec![
                        flag_row(CHAT_LINKS_FLAG, chat_links_in_tab, window, cx),
                        flag_row(TERMINAL_LINKS_FLAG, links_in_tab, window, cx),
                    ],
                ),
                setup_guide_group(cx),
                super::command::group(kagan, cx),
                environment(kagan),
            ];
            if let Some(programs) = program_group(kagan, window, cx) {
                out.insert(1, programs);
            }
            out
        }
        Category::Remote => super::remote::groups(kagan, window, cx),
        Category::Appearance => vec![appearance_group(kagan, window, cx)],
        Category::Keyboard => super::keyboard::groups(kagan, window, cx),
        Category::Installed => {
            #[cfg(feature = "desktop")]
            {
                if crate::HostClient::global(cx).is_remote() {
                    vec![installed::remote_group()]
                } else {
                    let mut out = vec![installed::group(kagan, window, cx)];
                    if let Some(suggested) = super::suggested::group(cx) {
                        out.push(suggested);
                    }
                    out.push(group(
                        "activity",
                        "Activity",
                        vec![flag_row(PLUGIN_STATUS_FLAG, plugin_status, window, cx)],
                    ));
                    out
                }
            }
            #[cfg(not(feature = "desktop"))]
            {
                let _ = (kagan, plugin_status, window, cx);
                Vec::new()
            }
        }
        Category::Updates => vec![super::updates::group(kagan, window, cx)],
        Category::Plugin(id) => {
            #[cfg(feature = "desktop")]
            {
                plugins::groups(kagan, id, window, cx)
            }
            #[cfg(not(feature = "desktop"))]
            {
                let _ = (kagan, id, window, cx);
                Vec::new()
            }
        }
    };
    for group in &mut out {
        group.section = section.clone();
    }
    out
}

pub(super) fn groups_for(
    section: &Category,
    kagan: &Kagan,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) -> Vec<Group> {
    headed(section_groups(section, kagan, window, cx))
}

pub(super) fn plugin_entries(cx: &App) -> Vec<(PluginId, String)> {
    #[cfg(feature = "desktop")]
    {
        let Some(host) = PluginHost::try_global(cx) else {
            return Vec::new();
        };
        let host = host.read(cx);
        let actions: Vec<PluginId> = host
            .commands()
            .into_iter()
            .filter(|command| command.settings)
            .map(|command| command.plugin)
            .collect();
        host.status()
            .iter()
            .filter(|status| status.enabled)
            .filter(|status| {
                actions.contains(&status.id)
                    || host
                        .settings(&status.id)
                        .iter()
                        .any(|(_, setting, _)| !matches!(setting, Setting::Provider { .. }))
            })
            .map(|status| (status.id.clone(), status.name.as_str().to_owned()))
            .collect()
    }
    #[cfg(not(feature = "desktop"))]
    {
        let _ = cx;
        Vec::new()
    }
}
