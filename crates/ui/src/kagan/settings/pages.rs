use gpui::{App, Context, Window};
use kg_domain::{PluginId, Slot};
use kg_plugins::{PluginHost, Setting};

use super::Kagan;
use super::appearance::{density_row, mode_group, terminal_size, theme_group};
use super::fonts::{FontKind, font_row};
use super::general::{
    CHAT_LINKS_FLAG, COPY_ON_SELECT_FLAG, PLUGIN_STATUS_FLAG, TERMINAL_LINKS_FLAG, USAGE_FLAG,
    agents, branch_group, environment, flag_row, program_group, setup_guide_group,
};
use super::indexes;
use super::installed;
use super::plugins;
use super::row::{Group, group};
use crate::kagan::settings::nav::state::Category;

pub(super) fn groups(kagan: &Kagan, window: &mut Window, cx: &mut Context<Kagan>) -> Vec<Group> {
    let prefs = kagan.prefs.read(cx);
    let (agent, notify) = (prefs.agent_integration, prefs.notify);
    let (confirm_archive, plugin_status) = (prefs.confirm_archive, prefs.plugin_status);
    let (copy_on_select, links_in_tab) = (prefs.copy_on_select, prefs.links_in_tab);
    let chat_links_in_tab = prefs.chat_links_in_browser;
    let usage_limits = prefs.usage_limits;
    let appearance = appearance_group(kagan, window, cx);
    let mut out = vec![within(
        agents(kagan, agent, notify, confirm_archive, window, cx),
        Category::General,
    )];
    // The Programs group follows Agents, as docs/look.md lists it; the door belongs with them.
    if let Some(programs) = program_group(kagan, window, cx) {
        out.push(within(programs, Category::General));
    }
    out.extend([
        within(
            super::general::archived_group(kagan, window, cx),
            Category::General,
        ),
        within(branch_group(kagan, window, cx), Category::General),
        within(
            group(
                "terminal",
                "Terminal",
                vec![flag_row(COPY_ON_SELECT_FLAG, copy_on_select, window, cx)],
            ),
            Category::General,
        ),
        within(
            group(
                "links",
                "Links",
                vec![
                    flag_row(CHAT_LINKS_FLAG, chat_links_in_tab, window, cx),
                    flag_row(TERMINAL_LINKS_FLAG, links_in_tab, window, cx),
                ],
            ),
            Category::General,
        ),
        within(setup_guide_group(cx), Category::General),
        within(super::command::group(kagan, cx), Category::General),
        within(environment(kagan), Category::General),
        within(appearance, Category::Appearance),
    ]);
    out.extend(
        super::keyboard::groups(kagan, window, cx)
            .into_iter()
            .map(|group| within(group, Category::Keyboard)),
    );
    let installed = installed::group(kagan, window, cx);
    let slots = Slot::ALL.map(|slot| super::slots::row(kagan, slot, window, cx));
    out.push(within(installed, Category::Installed));
    // The disclosure is the last row of the card above, so the machinery it opens sits next.
    if kagan.settings.advanced {
        out.push(within(indexes::group(kagan, cx), Category::Installed));
    }
    if let Some(suggested) = super::suggested::group(cx) {
        out.push(within(suggested, Category::Installed));
    }
    out.push(within(
        group(
            "usage",
            "Usage",
            vec![flag_row(USAGE_FLAG, usage_limits, window, cx)],
        ),
        Category::General,
    ));
    out.push(within(
        group(
            "activity",
            "Activity",
            vec![flag_row(PLUGIN_STATUS_FLAG, plugin_status, window, cx)],
        ),
        Category::Installed,
    ));
    out.push(within(
        group("slots", "Replace parts", slots.into()),
        Category::Installed,
    ));
    out.push(within(
        super::updates::group(kagan, window, cx),
        Category::Updates,
    ));
    for (id, _) in plugin_entries(cx) {
        for group in plugins::groups(kagan, &id, window, cx) {
            out.push(within(group, Category::Plugin(id.clone())));
        }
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

fn within(mut group: Group, section: Category) -> Group {
    group.section = section;
    group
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

pub(super) fn groups_for(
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
    let usage_limits = prefs.usage_limits;
    let out = match section {
        Category::General => {
            let mut out = vec![within(
                agents(kagan, agent, notify, confirm_archive, window, cx),
                Category::General,
            )];
            if let Some(programs) = program_group(kagan, window, cx) {
                out.push(within(programs, Category::General));
            }
            out.extend([
                within(
                    super::general::archived_group(kagan, window, cx),
                    Category::General,
                ),
                within(branch_group(kagan, window, cx), Category::General),
                within(
                    group(
                        "terminal",
                        "Terminal",
                        vec![flag_row(COPY_ON_SELECT_FLAG, copy_on_select, window, cx)],
                    ),
                    Category::General,
                ),
                within(
                    group(
                        "links",
                        "Links",
                        vec![
                            flag_row(CHAT_LINKS_FLAG, chat_links_in_tab, window, cx),
                            flag_row(TERMINAL_LINKS_FLAG, links_in_tab, window, cx),
                        ],
                    ),
                    Category::General,
                ),
                within(setup_guide_group(cx), Category::General),
                within(super::command::group(kagan, cx), Category::General),
                within(environment(kagan), Category::General),
                within(
                    group(
                        "usage",
                        "Usage",
                        vec![flag_row(USAGE_FLAG, usage_limits, window, cx)],
                    ),
                    Category::General,
                ),
            ]);
            out
        }
        Category::Appearance => vec![within(
            appearance_group(kagan, window, cx),
            Category::Appearance,
        )],
        Category::Keyboard => super::keyboard::groups(kagan, window, cx)
            .into_iter()
            .map(|group| within(group, Category::Keyboard))
            .collect(),
        Category::Installed => {
            let mut out = vec![within(
                installed::group(kagan, window, cx),
                Category::Installed,
            )];
            if kagan.settings.advanced {
                out.push(within(indexes::group(kagan, cx), Category::Installed));
            }
            if let Some(suggested) = super::suggested::group(cx) {
                out.push(within(suggested, Category::Installed));
            }
            out.push(within(
                group(
                    "activity",
                    "Activity",
                    vec![flag_row(PLUGIN_STATUS_FLAG, plugin_status, window, cx)],
                ),
                Category::Installed,
            ));
            let slots = Slot::ALL.map(|slot| super::slots::row(kagan, slot, window, cx));
            out.push(within(
                group("slots", "Replace parts", slots.into()),
                Category::Installed,
            ));
            out
        }
        Category::Updates => vec![within(
            super::updates::group(kagan, window, cx),
            Category::Updates,
        )],
        Category::Plugin(id) => plugins::groups(kagan, id, window, cx)
            .into_iter()
            .map(|group| within(group, Category::Plugin(id.clone())))
            .collect(),
    };
    headed(out)
}

pub(super) fn plugin_entries(cx: &App) -> Vec<(PluginId, String)> {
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
