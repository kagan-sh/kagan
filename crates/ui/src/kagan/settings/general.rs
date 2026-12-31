use gpui::{
    App, Context, Focusable as _, IntoElement, ParentElement as _, Styled as _, Window, div, px,
};
use kg_domain::{NotifyLevel, Op, PreferenceOp};
use kg_kit::component::input::Input;
use kg_kit::component::{ActiveTheme as _, FocusableExt as _, Sizable as _, h_flex};
use serde_json::json;

use super::Kagan;
use super::row::{Group, Row, group, row, save, switch};
use crate::design::{self, geometry::forms};
use crate::kagan::settings::row::set_flag;
use crate::theme::{SpaceStep, TypeScale as _, space};
use crate::ui_registry::Facts;

pub(super) fn phone_companion_group(window: &mut Window, cx: &mut Context<Kagan>) -> Option<Group> {
    let control = crate::phone_host::phone_host(cx)?;
    let status = control.status();
    let toggle_control = std::sync::Arc::clone(&control);
    let note = if let Some(error) = &status.error {
        error.clone()
    } else if let Some(endpoint) = &status.endpoint {
        format!(
            "Direct Noise IK listener active on {endpoint}. Worktrees, SQLite, and plugins stay on this computer."
        )
    } else {
        "Allow the Kagan phone companion app to connect directly over Noise IK without a cloud account.".to_owned()
    };
    let mut rows = vec![row(
        "pair-phone-toggle",
        "Pair phone",
        &note,
        switch(
            "pair-phone-switch",
            "Pair phone",
            status.enabled,
            window,
            cx,
            move |on, _, cx| {
                let _ = toggle_control.set_enabled(on);
                cx.refresh_windows();
            },
        ),
    )];
    if status.enabled {
        let refresh_control = std::sync::Arc::clone(&control);
        if let Some(uri) = status.pairing_uri.clone() {
            let copy_uri = uri;
            let confirm_control = std::sync::Arc::clone(&control);
            let pending = status.pending_device_id.as_deref();
            let fingerprint = status.pending_fingerprint.as_deref();
            let code_note = match (status.pairing_code.as_deref(), pending, fingerprint) {
                (Some(code), Some(id), Some(fingerprint)) => format!(
                    "Code {code} · Device {fingerprint} ({id}) redeemed this link. Approve only if it matches your device."
                ),
                (Some(code), Some(id), None) => {
                    format!("Code {code} · Device {id} redeemed this link.")
                }
                (Some(code), None, _) => {
                    format!("Code {code} · Waiting for a device to redeem this link.")
                }
                (None, Some(id), Some(fingerprint)) => {
                    format!("Device {fingerprint} ({id}) redeemed this link.")
                }
                (None, Some(id), None) => format!("Device {id} redeemed this link."),
                (None, None, _) => "One-time pairing link for your phone.".to_owned(),
            };
            let approve = design::Button::primary("pair-phone-confirm", "Approve").on_click(
                move |_, _, cx| {
                    let _ = confirm_control.confirm_pairing();
                    cx.refresh_windows();
                },
            );
            let approve = if pending.is_some() {
                approve
            } else {
                approve.disabled("Waiting for a device to redeem this link.")
            };
            let actions = h_flex()
                .gap(px(space(SpaceStep::Xs, cx)))
                .child(
                    design::Button::secondary("pair-phone-copy", "Copy link").on_click(
                        move |_, _, cx| {
                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                copy_uri.clone(),
                            ));
                        },
                    ),
                )
                .child(approve)
                .child(
                    design::Button::secondary("pair-phone-rotate", "New link").on_click(
                        move |_, _, cx| {
                            let _ = refresh_control.refresh_pairing();
                            cx.refresh_windows();
                        },
                    ),
                )
                .into_any_element();
            rows.push(row("pair-phone-link", "Pairing link", &code_note, actions));
        } else {
            let actions = design::Button::primary("pair-phone-start", "Pair a phone")
                .on_click(move |_, _, cx| {
                    let _ = refresh_control.refresh_pairing();
                    cx.refresh_windows();
                })
                .into_any_element();
            rows.push(row(
                "pair-phone-link",
                "Pair a device",
                "Generate a single-use encrypted pairing link. You still approve the device here.",
                actions,
            ));
        }
    }
    Some(group("phone-companion", "Phone companion", rows))
}

pub(super) fn setup_guide_group(cx: &mut Context<Kagan>) -> Group {
    group(
        "setup-guide",
        "Setup guide",
        vec![row(
            "setup-guide",
            "Setup guide",
            "Show the first steps again on the empty window.",
            design::Button::secondary("setup-guide-show", "Show setup guide")
                .on_click(cx.listener(|this, _, _, cx| {
                    crate::kagan::setup_guide::set_setup_guide(this, true, cx);
                }))
                .into_any_element(),
        )],
    )
}

pub(super) fn branch_group(kagan: &Kagan, window: &Window, cx: &App) -> Group {
    let input = kagan.settings.branch_prefix.clone();
    let text = input.read(cx).value().trim().to_owned();
    let valid = kg_domain::prefs::valid_branch_prefix(&text);
    let danger = cx.theme().danger;
    let note = if valid {
        "Goes in front of the branch names kagan makes. It must end in / or -, such as feat/. Empty adds nothing.".to_owned()
    } else {
        format!(
            "Not a valid branch start. {}",
            kg_domain::prefs::BRANCH_PREFIX_RULE
        )
    };
    let field = design::Field::new("branch-prefix")
        .facts(Facts::input("Branch prefix", &input, cx))
        .focused(input.focus_handle(cx).is_focused(window))
        .invalid(!valid)
        .render(
            Input::new(&input)
                .bordered(false)
                .focus_ring(false)
                .small()
                .text_size(px(crate::theme::type_body(cx)))
                .w(px(forms::BRANCH_PREFIX_WIDTH)),
            cx,
        );
    let mut prefix = row(
        "branch-prefix",
        "Branch prefix",
        &note,
        div()
            .w(px(forms::BRANCH_PREFIX_WIDTH))
            .child(field)
            .into_any_element(),
    );
    if !valid {
        prefix.note_content = Some(div().text_color(danger).child(note).into_any_element());
    }
    group("branches", "Branches", vec![prefix])
}

pub(super) fn general(
    agent: bool,
    notify: NotifyLevel,
    confirm_archive: bool,
    window: &mut Window,
    cx: &mut App,
) -> Group {
    group(
        "agents",
        "Agents",
        vec![
            row(
                "agent-integration",
                "Agent integration",
                "Off keeps kagan’s tools out of the agents it starts.",
                switch(
                    "agent-integration",
                    "Agent integration",
                    agent,
                    window,
                    cx,
                    |on, _, cx| {
                        set_flag(kg_domain::prefs::AGENT_INTEGRATION, on, cx);
                    },
                ),
            ),
            notify_row(notify, window, cx),
            row(
                "confirm-archive",
                "Ask before archiving",
                "Ask before a thread's child threads leave with it.",
                switch(
                    "confirm-archive",
                    "Ask before archiving",
                    confirm_archive,
                    window,
                    cx,
                    |on, _, cx| {
                        set_flag(kg_domain::prefs::CONFIRM_ARCHIVE, on, cx);
                    },
                ),
            ),
        ],
    )
}

pub(super) fn archived_group(kagan: &Kagan, window: &mut Window, cx: &mut App) -> Group {
    let on = kagan.prefs.read(cx).delete_archived;
    let days = &kagan.settings.archive_days;
    let typed = days.read(cx).value().trim().to_owned();
    let (low, high) = (
        kg_domain::prefs::DELETE_ARCHIVED_DAYS_MIN,
        kg_domain::prefs::DELETE_ARCHIVED_DAYS_MAX,
    );
    // A value the field will not save says so where the person typed it, so it never reads as
    // saved. A whole number above u64's range is still a whole number, so it names the range.
    let range_note = || format!("Not saved. Use {low} to {high} days.");
    let kept_note = || {
        format!(
            "Kagan checks while it runs: a thread archived longer than this is deleted with its history. A thread in a personal folder stays archived, and its files are kept. From {low} to {high} days."
        )
    };
    let (note, invalid) = match typed.parse::<u64>() {
        Err(_) if typed.is_empty() => (range_note(), true),
        Err(_) if typed.parse::<u128>().is_ok() => (range_note(), true),
        Err(_) => (
            format!("Not saved: that is not a whole number. Use {low} to {high} days."),
            true,
        ),
        Ok(days) if kg_domain::prefs::delete_archived_days(days).is_none() => (range_note(), true),
        _ => (kept_note(), false),
    };
    let field = crate::design::Field::new("delete-archived-days")
        .facts(Facts::input("Days an archived thread is kept", days, cx))
        .focused(days.focus_handle(cx).is_focused(window))
        .render(
            Input::new(days)
                .bordered(false)
                .focus_ring(false)
                .text_size(px(crate::theme::type_body(cx)))
                .w(px(crate::design::fixed::NUMBER_FIELD))
                .min_h(px(crate::design::fixed::FORM_CONTROL_HEIGHT)),
            cx,
        );
    let control = h_flex()
        .gap(px(space(SpaceStep::Sm, cx)))
        .items_center()
        .child(div().w(px(crate::design::fixed::NUMBER_FIELD)).child(field))
        .child(
            div()
                .type_caption(cx)
                .text_color(cx.theme().muted_foreground)
                .child("days"),
        )
        .child(switch(
            "delete-archived",
            "Delete archived threads",
            on,
            window,
            cx,
            |on, _, cx| {
                set_flag(kg_domain::prefs::DELETE_ARCHIVED, on, cx);
            },
        ))
        .into_any_element();
    let mut archived = row(
        "archived-cleanup",
        "Delete archived threads after",
        &note,
        control,
    );
    if invalid {
        archived.note_content = Some(
            div()
                .text_color(cx.theme().danger)
                .child(note)
                .into_any_element(),
        );
    }
    group("archived", "Archived", vec![archived])
}

pub(super) fn notify_row(level: NotifyLevel, window: &mut Window, cx: &mut App) -> Row {
    let choices = [
        (NotifyLevel::All, "all", "All"),
        (NotifyLevel::Asks, "asks", "Questions"),
        (NotifyLevel::Off, "off", "Off"),
    ];
    let mut control = crate::design::Segmented::new("notify", "Notifications");
    for (choice, id, label) in choices {
        control = control.segment(crate::design::Segment::new(
            format!("notify-{id}"),
            label,
            choice == level,
            move |_, _, cx| {
                save(
                    Op::Preference(PreferenceOp::Set {
                        key: kg_domain::prefs::NOTIFY.into(),
                        value: json!(choice),
                    }),
                    cx,
                );
            },
        ));
    }
    row(
        "notify",
        "Notifications",
        "Post a system notification for a thread that is off screen: for every reply, only for its questions, or never.",
        control.render(window, cx),
    )
}

// The agent rules row sits in the Agents group: a second group in General would add a heading.
pub(super) fn agents(
    kagan: &Kagan,
    agent: bool,
    notify: NotifyLevel,
    confirm_archive: bool,
    window: &mut Window,
    cx: &mut App,
) -> Group {
    let mut group = general(agent, notify, confirm_archive, window, cx);
    let mut rules = row(
        "agent-rules",
        "Agent rules",
        "Text each agent is told when it starts. Projects add their own from the project menu.",
        kagan.settings.rules.clone().into_any_element(),
    );
    rules.wide = true;
    group.rows.push(rules);
    group
}

// The default program lives on the project's own page; this row is the door the
// Settings search leads to, and it names the project it opens.
pub(super) fn program_group(kagan: &Kagan, window: &mut Window, cx: &mut App) -> Option<Group> {
    let project = kagan
        .screen
        .covered_thread(cx)
        .and_then(|thread| {
            kagan
                .record(&thread, cx)
                .map(|thread| thread.project_id.clone())
        })
        .or_else(|| {
            kagan
                .sidebar
                .read(cx)
                .listing
                .projects
                .first()
                .map(|project| project.id.clone())
        })?;
    let name = kagan
        .sidebar
        .read(cx)
        .project(&project)
        .map_or_default(|project| project.name.clone());
    let focus = crate::design::tab_stop(window, cx, "program-door-focus");
    let door = design::Button::secondary("program-door", "Open the project")
        .focus(&focus)
        .on_click(move |_, _, cx| {
            save(
                Op::Settings(kg_domain::SettingsOp::Project {
                    id: project.clone(),
                }),
                cx,
            );
        });
    let mut row = row(
        "default-program",
        "Default program",
        &format!("Each project sets its own on its page. {name} starts its new threads with it."),
        door.into_any_element(),
    );
    row.keywords = "programs agents".into();
    Some(group("program", "Programs", vec![row]))
}

#[derive(Clone, Copy)]
pub(super) struct Flag {
    pub(super) id: &'static str,
    pub(super) title: &'static str,
    pub(super) body: &'static str,
    pub(super) key: &'static str,
}

#[cfg(feature = "desktop")]
pub(super) const PLUGIN_STATUS_FLAG: Flag = Flag {
    id: "plugin-status",
    title: "Plugin status",
    body: "Show items that plugins add to the activity strip. Off hides them all; each plugin can still be turned off in Installed.",
    key: kg_domain::prefs::PLUGIN_STATUS,
};

pub(super) const COPY_ON_SELECT_FLAG: Flag = Flag {
    id: "copy-on-select",
    title: "Copy on select",
    body: "Selecting text copies it, in a terminal and in a chat.",
    key: kg_domain::prefs::TERMINAL_COPY_ON_SELECT,
};

pub(super) const CHAT_LINKS_FLAG: Flag = Flag {
    id: "chat-links",
    title: "Open chat links in the Browser tab",
    body: "Click a link in a chat to open it in the Browser tab. Off opens links in your system browser.",
    key: kg_domain::prefs::CHAT_LINKS_BROWSER,
};

pub(super) const TERMINAL_LINKS_FLAG: Flag = Flag {
    id: "terminal-links",
    title: "Open terminal links in the Browser tab",
    body: "Click a link in a terminal with Cmd, or Ctrl off macOS, to open it in the Browser tab. Off opens links in your system browser.",
    key: kg_domain::prefs::TERMINAL_LINKS_BROWSER,
};

pub(super) fn flag_row(flag: Flag, on: bool, window: &mut Window, cx: &mut App) -> Row {
    let key = flag.key;
    row(
        flag.id,
        flag.title,
        flag.body,
        switch(flag.id, flag.title, on, window, cx, move |on, _, cx| {
            set_flag(key, on, cx);
        }),
    )
}

pub(super) fn environment(kagan: &Kagan) -> Group {
    group(
        "environment",
        "Environment variables",
        vec![row(
            "environment-variables",
            "Variables",
            "Set once for every program kagan starts. A value is hidden after you set it.",
            kagan.settings.variables.clone().into_any_element(),
        )],
    )
}
