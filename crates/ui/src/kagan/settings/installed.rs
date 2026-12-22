use crate::design::{self, Empty, SpaceStep, space};
use crate::theme::TypeScale as _;

use gpui::{
    AnyElement, App, Context, ElementId, FocusHandle, Focusable as _, InteractiveElement,
    IntoElement, ParentElement as _, Role, Styled as _, Window, div, px,
};
use kg_domain::{PluginId, PluginOp, RailAction, is_git_source};
use kg_kit::component::input::Input;
use kg_kit::component::{ActiveTheme as _, Sizable as _, h_flex};
use kg_plugins::{PluginHost, PluginState, PluginStatus};

use super::Kagan;
use super::pages::set_flag;
use super::row::{Group, Row, row, switch};
use crate::kagan::controls::{act, answer, dispatch};
use crate::kagan::plugin_actions::{
    CheckPluginUpdates, InstallPlugin, ReloadPlugin, RemovePlugin, ShowPluginLogs,
    ToggleInstallForm, TogglePluginDetails, TogglePluginEnabled, UpdateAllPlugins, UpdatePlugin,
    set_rail,
};
use crate::theme::{SpaceScale as _, Tone};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

mod log;
mod waiting;

use log::log_row;
use waiting::{install_state, install_waiting_row};

pub(super) fn group(kagan: &Kagan, window: &mut Window, cx: &mut Context<Kagan>) -> Group {
    let (statuses, safe_mode, forced) = match PluginHost::try_global(cx) {
        Some(host) => {
            let host = host.read(cx);
            (host.status(), host.safe_mode(), host.safe_mode_forced())
        }
        None => (Vec::new(), false, false),
    };
    let installing = install_state(cx);
    let empty = statuses.is_empty();
    let busy = installing.is_some();
    let mut rows = vec![safe_mode_row(safe_mode, forced, window, cx)];
    if let Some(state) = installing {
        rows.push(install_waiting_row(state));
    } else {
        if kagan.plugins.form || !empty {
            rows.push(install_row(kagan));
        }
        if kagan.plugins.form {
            rows.push(form_row(kagan, cx));
        }
    }
    if empty && !busy {
        rows.push(empty_row(kagan, cx));
    }
    if statuses
        .iter()
        .any(|status| kg_domain::is_git_source(&status.source))
    {
        rows.push(updates_row(kagan));
    }
    for status in &statuses {
        rows.extend(plugin_rows(kagan, status, window, cx));
    }
    let hidden: Vec<PluginId> = kagan.sidebar.read(cx).hidden_rail.iter().cloned().collect();
    for id in &hidden {
        let name = statuses
            .iter()
            .find(|status| &status.id == id)
            .map_or(id.0.as_str(), |status| status.name.as_str());
        rows.push(rail_row(id, name));
    }
    rows.push(advanced_row(kagan, cx));
    super::row::group("installed", "", rows)
}

fn safe_mode_row(on: bool, forced: bool, window: &mut Window, cx: &mut Context<Kagan>) -> Row {
    let title = if on {
        "Safe mode is on — plugins are paused"
    } else {
        "Safe mode"
    };
    let note = if forced {
        "Started with --safe-mode. Restart kagan without it to turn plugins back on; grants and data are kept."
    } else if on {
        "No plugin runs and built-in views fill the slots. Grants and data are kept."
    } else {
        "Pause every plugin and fill its slots with built-in views. Grants and data are kept."
    };
    let control = if forced {
        div().into_any_element()
    } else {
        switch(
            "plugin-safe-mode",
            "Safe mode",
            on,
            window,
            cx,
            |on, _, cx| set_flag(kg_domain::prefs::PLUGIN_SAFE_MODE, on, cx),
        )
    };
    row("safe-mode", title, note, control)
}

fn empty_row(kagan: &Kagan, cx: &mut Context<Kagan>) -> Row {
    let mut empty = Empty::new(
        "installed-empty",
        "No plugins yet.",
        crate::kagan::setup_guide::PLUGIN_ADDS,
        kg_kit::icons::IconName::Puzzle,
    );
    if !kagan.plugins.form {
        let install = design::Button::primary("plugin-install-open", "Install a plugin…")
            .on_click(dispatch(ToggleInstallForm));
        let make = design::Button::quiet("plugin-empty-make", "Make one with an agent…")
            .on_click(cx.listener(|this, _, window, cx| this.add_plugin(window, cx)));
        empty = empty.action(
            h_flex()
                .justify_center()
                .gap_sm(cx)
                .child(install)
                .child(make),
        );
    }
    Row {
        wide: true,
        bare: true,
        ..row("none-empty", "", "", empty.into_any_element())
    }
}

fn advanced_row(kagan: &Kagan, cx: &mut Context<Kagan>) -> Row {
    let open = kagan.settings.advanced;
    let label = if open { "Hide" } else { "Show" };
    row(
        "advanced",
        "Advanced",
        "Plugin indexes: git sources kagan reads for plugins.",
        design::Button::quiet("plugin-indexes-toggle", label)
            .on_click(cx.listener(|this, _, _, cx| {
                this.settings.advanced = !this.settings.advanced;
                cx.notify();
            }))
            .into_any_element(),
    )
}

fn rail_row(id: &PluginId, name: &str) -> Row {
    let show = {
        let id = id.clone();
        design::Button::secondary(format!("rail-show-{}", id.0), "Show")
            .on_click(move |_, _, cx| set_rail(id.clone(), RailAction::Show, cx))
    };
    row(
        &format!("rail-hidden-{}", id.0),
        &format!("{name} icons are hidden from the rail"),
        "They still open from menus, kg and the command palette.",
        show.into_any_element(),
    )
}

fn install_row(kagan: &Kagan) -> Row {
    let label = if kagan.plugins.form {
        "Cancel"
    } else {
        "Install plugin…"
    };
    row(
        "install",
        "Install a plugin",
        "A folder on this computer, or a git address with a ref: git:<url>@<ref>.",
        design::Button::quiet("plugin-install-open", label)
            .on_click(dispatch(ToggleInstallForm))
            .into_any_element(),
    )
}

fn updates_row(kagan: &Kagan) -> Row {
    let busy = kagan.plugins.busy;
    let mut check = design::Button::secondary("plugin-updates-check", "Check for updates")
        .on_click(dispatch(CheckPluginUpdates));
    if busy {
        check = check.disabled("Checking for updates");
    }
    let check = check.into_any_element();
    let found = kagan.plugins.updates.as_ref();
    let behind: Vec<&str> = found.map_or_default(|found| {
        found
            .plugins
            .iter()
            .map(|plugin| plugin.name.as_str())
            .collect()
    });
    if let Some(note) = &kagan.plugins.note {
        return row("plugin-updates", "Plugin updates", note, check);
    }
    if !behind.is_empty() {
        let mut all = design::Button::secondary("plugin-updates-all", "Update all")
            .on_click(dispatch(UpdateAllPlugins));
        if busy {
            all = all.disabled("Updating plugins");
        }
        let all = all.into_any_element();
        return row(
            "plugin-updates",
            "Plugin updates",
            &format!("Behind their ref: {}.", behind.join(", ")),
            all,
        );
    }
    let note = match found {
        Some(found) if !found.failed.is_empty() => found.failed.join(" "),
        Some(_) => "Every git plugin is up to date.".to_owned(),
        None => "Looks for a newer commit on each git plugin's ref. A plugin pinned to a commit is skipped.".to_owned(),
    };
    row("plugin-updates", "Plugin updates", &note, check)
}

fn form_row(kagan: &Kagan, cx: &mut Context<Kagan>) -> Row {
    let field = kagan.plugins.source.focus_handle(cx);
    let source = div()
        .id("plugin-source")
        .ui_observe_as(Facts::input(
            "Plugin folder or git address",
            &kagan.plugins.source,
            cx,
        ))
        .flex_1()
        .min_w_0()
        .child(
            Input::new(&kagan.plugins.source)
                .text_size(gpui::px(crate::theme::type_body(cx)))
                .small(),
        );
    let install =
        design::Button::primary("plugin-install", "Install").on_click(move |_, window, cx| {
            window.focus(&field, cx);
            window.dispatch_action(Box::new(InstallPlugin), cx);
        });
    let choose = design::Button::secondary("plugin-choose-folder", "Choose…")
        .on_click(cx.listener(|this, _, _, cx| this.choose_plugin_folder(cx)));
    Row {
        wide: true,
        bare: true,
        ..row(
            "install-form",
            "Folder or git address",
            "",
            div()
                .id("plugin-install-form")
                .key_context("PluginInstall")
                .on_action(cx.listener(|this, _: &InstallPlugin, _, cx| this.install_plugin(cx)))
                .child(
                    h_flex()
                        .gap_sm(cx)
                        .child(source)
                        .child(choose)
                        .child(install),
                )
                .into_any_element(),
        )
    }
}

fn plugin_rows(
    kagan: &Kagan,
    status: &PluginStatus,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) -> Vec<Row> {
    let id = status.id.clone();
    let open = kagan.plugins.expanded.as_ref() == Some(&id);
    let version = status
        .version
        .as_deref()
        .map_or(String::new(), |version| format!(" {version}"));
    let outdated = match &status.state {
        PluginState::Outdated { reason } => Some(reason.clone()),
        PluginState::Ready => None,
    };
    let mut parts = Vec::new();
    if outdated.is_none() {
        if status.error.as_deref().is_some() {
            parts.push("Failed".to_owned());
        } else if !status.enabled {
            parts.push("Off".to_owned());
        }
        if let Some(note) = status.note.as_deref() {
            parts.push(note.to_owned());
        }
        if let Some(kept) = status.kept.as_deref() {
            parts.push(kept.to_owned());
        }
        let addition = addition_note(status, cx);
        if !addition.is_empty() {
            parts.push(addition);
        }
    }
    let note = outdated.clone().unwrap_or_else(|| parts.join(" · "));
    let (head, focus) = plugin_head(kagan, status, outdated.as_deref(), window, cx);
    let mut head = row(
        &id.0,
        &format!("{}{version}", status.name.as_str()),
        &note,
        head,
    );
    if outdated.is_some() {
        head.note_content = Some(
            div()
                .type_caption(cx)
                .text_color(Tone::Needs.color(cx))
                .child(note.clone())
                .into_any_element(),
        );
    }
    let mut rows = vec![head];
    if open {
        rows.push(details_row(status, &focus, cx));
        if let Some((logged, text)) = &kagan.plugins.logs
            && *logged == id
        {
            rows.push(log_row(logged, text, cx));
        }
    }
    rows
}

fn plugin_head(
    kagan: &Kagan,
    status: &PluginStatus,
    outdated: Option<&str>,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) -> (AnyElement, FocusHandle) {
    let id = status.id.clone();
    let open = kagan.plugins.expanded.as_ref() == Some(&id);
    let focus = crate::design::tab_stop(
        window,
        cx,
        ElementId::Name(format!("plugin-row-focus-{}", id.0).into()),
    );
    if kagan.plugins.focus.as_ref() == Some(&id) {
        let focus = focus.clone();
        cx.defer_in(window, move |this, window, cx| {
            this.plugins.focus = None;
            window.focus(&focus, cx);
        });
    }
    let switch_focus = focus.clone();
    let toggle = switch(
        &format!("plugin-{}", id.0),
        status.name.as_str(),
        status.enabled,
        window,
        cx,
        move |_, window, cx| {
            window.focus(&switch_focus, cx);
            window.dispatch_action(Box::new(TogglePluginEnabled), cx);
        },
    );
    let details = act(
        format!("plugin-details-{}", id.0),
        if open { "Hide details" } else { "Details…" },
        focus.clone(),
        TogglePluginDetails,
    );
    let keyed = if is_git_source(&status.source) {
        "PluginRow PluginUpdate"
    } else {
        "PluginRow"
    };
    // The row's own controls are its anchor: a focus stop on the details and the switch, with no
    // decoration standing in for one.
    let mut head = h_flex()
        .id(ElementId::Name(format!("plugin-row-{}", id.0).into()))
        .ui_observe_as(Facts {
            role: Role::ListBoxOption,
            focus: Some(focus.clone()),
            ..Facts::button(status.name.as_str().to_owned())
        })
        .track_focus(&focus)
        .tab_stop(true)
        .key_context(keyed)
        .focus(|row| row.border_1().border_color(cx.theme().ring))
        .rounded(cx.theme().radius)
        .px(px(space(SpaceStep::Xs, cx)))
        .gap_sm(cx)
        .items_center()
        .type_caption(cx)
        .text_color(cx.theme().muted_foreground);
    if outdated.is_some() && is_git_source(&status.source) {
        head = head.child(act(
            format!("plugin-update-{}", id.0),
            "Update",
            focus.clone(),
            UpdatePlugin,
        ));
    }
    let head = head.child(details).child(toggle);
    let head = row_keys(head, &id, is_git_source(&status.source), cx);
    (head.into_any_element(), focus)
}

fn addition_note(status: &PluginStatus, cx: &mut Context<Kagan>) -> String {
    if !status.enabled {
        return String::new();
    }
    let id = status.id.clone();
    let mut parts = Vec::new();
    if let Ok(list) = kg_plugins::contributions(cx)
        && let Some((_, ui)) = list.iter().find(|(plugin, _)| plugin == &id)
    {
        for panel in &ui.panels {
            match (panel.replaces, panel.placement) {
                (Some(slot), _) => parts.push(format!("offers a {}", slot.name())),
                (None, _) => parts.push(panel.title.clone()),
            }
        }
    }
    if let Some(host) = PluginHost::try_global(cx) {
        let host = host.read(cx);
        let commands = host
            .commands()
            .iter()
            .filter(|command| command.plugin == id)
            .count();
        let settings = host.settings(&id).len();
        if settings > 0 {
            parts.push(format!(
                "{settings} {}",
                if settings == 1 { "setting" } else { "settings" }
            ));
        }
        if commands > 0 {
            parts.push(format!(
                "{commands} {}",
                if commands == 1 { "command" } else { "commands" }
            ));
        }
    }
    match parts.len() {
        0 => String::new(),
        1 => format!("Adds {}.", parts[0]),
        _ => {
            let last = parts.pop().unwrap_or_default();
            format!("Adds {} and {last}.", parts.join(", "))
        }
    }
}

fn row_keys<E: InteractiveElement>(row: E, id: &PluginId, git: bool, cx: &mut Context<Kagan>) -> E {
    let row = answer::<TogglePluginDetails, _>(row, id, cx, |this, id, cx| {
        this.toggle_details(id, cx);
    });
    let row = answer::<TogglePluginEnabled, _>(row, id, cx, |this, id, cx| {
        this.toggle_plugin_enabled(id, cx);
    });
    let row = if git {
        answer::<UpdatePlugin, _>(row, id, cx, |this, id, cx| {
            let op = PluginOp::Update {
                target: kg_domain::UpdateTarget::One(id.clone()),
                thread_id: None,
            };
            this.plugin_op(op, "update the plugin", |_, _, _| {}, cx);
        })
    } else {
        row
    };
    let row = answer::<ReloadPlugin, _>(row, id, cx, |this, id, cx| {
        let op = PluginOp::Reload {
            id: id.clone(),
            thread_id: None,
        };
        this.plugin_op(op, "reload the plugin", |_, _, _| {}, cx);
    });
    let row = answer::<ShowPluginLogs, _>(row, id, cx, |this, id, cx| {
        this.show_plugin_logs(id, cx);
    });
    answer::<RemovePlugin, _>(row, id, cx, |this, id, cx| {
        let op = PluginOp::Remove {
            id: id.clone(),
            thread_id: None,
        };
        this.plugin_op(op, "remove the plugin", |_, _, _| {}, cx);
    })
}

fn details_row(status: &PluginStatus, focus: &gpui::FocusHandle, cx: &App) -> Row {
    let id = status.id.clone();
    let powers = if status.powers.is_empty() {
        "no powers".to_owned()
    } else {
        status.powers.join("; ")
    };
    let mut note = format!("{} · {powers}", status.source);
    if let Some(error) = status.error.as_deref() {
        note = format!("{note} · {error}");
    }
    if let Some(extra) = status.note.as_deref() {
        note = format!("{note} · {extra}");
    }
    if let Some(extra) = status.kept.as_deref() {
        note = format!("{note} · {extra}");
    }
    let git = is_git_source(&status.source);
    let outdated = matches!(status.state, PluginState::Outdated { .. });
    let mut actions = h_flex().gap_sm(cx).flex_wrap();
    if git && !outdated {
        actions = actions.child(act(
            format!("plugin-update-{}", id.0),
            "Update",
            focus.clone(),
            UpdatePlugin,
        ));
    }
    let actions = actions
        .child(act(
            format!("plugin-reload-{}", id.0),
            "Reload",
            focus.clone(),
            ReloadPlugin,
        ))
        .child(act(
            format!("plugin-logs-{}", id.0),
            "Logs",
            focus.clone(),
            ShowPluginLogs,
        ))
        .child(act(
            format!("plugin-remove-{}", id.0),
            "Remove…",
            focus.clone(),
            RemovePlugin,
        ));
    Row {
        wide: true,
        ..row(
            &format!("{}-details", id.0),
            "Details",
            &note,
            actions.into_any_element(),
        )
    }
}

pub(in crate::kagan) fn update_outcome(
    updated: &[PluginId],
    failed: &[String],
    needs_approval: &[PluginId],
) -> String {
    let mut parts = Vec::new();
    if !updated.is_empty() {
        let names: Vec<&str> = updated.iter().map(|id| id.0.as_str()).collect();
        parts.push(format!("Updated {}.", names.join(", ")));
    }
    parts.extend(failed.iter().map(|line| format!("Not updated: {line}.")));
    for id in needs_approval {
        parts.push(format!(
            "{} needs approval for new powers: update it alone to approve them.",
            id.0
        ));
    }
    if parts.is_empty() {
        "Nothing to update.".to_owned()
    } else {
        parts.join(" ")
    }
}

#[cfg(test)]
mod tests {
    use kg_domain::PluginId;

    use super::update_outcome;

    #[test]
    fn an_update_outcome_names_each_failure_and_each_plugin_that_needs_approval() {
        let note = update_outcome(
            &[PluginId("dev.test.a".into())],
            &["dev.test.b: remote is gone".into()],
            &[PluginId("dev.test.c".into())],
        );
        assert!(note.contains("dev.test.b: remote is gone"), "{note}");
        assert!(note.contains("dev.test.c"), "{note}");
        assert!(note.contains("approve"), "{note}");
    }
}
