use gpui_kit::component::button::Button;
use gpui_kit::component::input::Input;
use gpui_kit::component::{ActiveTheme as _, FocusableExt as _, Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Context, Focusable as _, IntoElement, ParentElement as _, Styled as _, Window, div, px,
};
use kg_domain::{NotifyLevel, Op, PreferenceOp};
use serde_json::json;

use super::Kagan;
use super::pages::set_flag;
use super::row::{Group, Row, group, row, save, switch};
use crate::kagan::controls::{control, reported};
use crate::theme::{SpaceStep, TypeScale as _, radius, space};
use crate::ui_registry::Facts;

pub(super) fn setup_guide_group(cx: &mut Context<Kagan>) -> Group {
    group(
        "setup-guide",
        "Setup guide",
        vec![row(
            "setup-guide",
            "Setup guide",
            "Show the first steps again on the empty window.",
            control(
                "setup-guide-show",
                Facts::button("Show setup guide"),
                Button::new("setup-guide-show-button")
                    .small()
                    .outline()
                    .label("Show setup guide")
                    .on_click(cx.listener(|this, _, _, cx| this.set_setup_guide(true, cx))),
            )
            .into_any_element(),
        )],
    )
}

pub(super) fn branch_group(kagan: &Kagan, cx: &App) -> Group {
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
    let field = control(
        "branch-prefix",
        Facts::input("Branch prefix", &input, cx),
        Input::new(&input).small().w(px(220.)),
    );
    let field = div()
        .rounded(px(radius(cx)))
        .when(!valid, |frame| frame.border_1().border_color(danger))
        .child(field.into_any_element());
    let mut prefix = row(
        "branch-prefix",
        "Branch prefix",
        &note,
        field.into_any_element(),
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
        Err(_) if typed.is_empty() => (kept_note(), false),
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
        (NotifyLevel::Asks, "asks", "Only when it asks me"),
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
    Row {
        wide: true,
        ..row(
            "notify",
            "Notifications",
            "Post a system notification for a thread that is off screen.",
            control.render(window, cx),
        )
    }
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

// The default program lives on the project's own page (decision 221); this row is the door the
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
    let focus = crate::kagan::tab_stop(window, cx, "program-door-focus");
    let opened = project.clone();
    let door = reported(
        "program-door",
        Facts {
            focus: Some(focus.clone()),
            ..Facts::button("Open the project")
        },
        Button::new("button-program-door")
            .small()
            .outline()
            .label("Open the project")
            .track_focus(&focus)
            .on_click(move |_, _, cx| {
                save(
                    Op::Settings(kg_domain::SettingsOp::Project { id: opened.clone() }),
                    cx,
                );
            }),
    );
    let mut row = row(
        "default-program",
        "Default program",
        &format!("Each project sets its own on its page. {name} starts its new threads with it."),
        door.into_any_element(),
    );
    row.keywords = "programs agents".into();
    Some(group("program", "Programs", vec![row]))
}

pub(super) fn usage_row(on: bool, window: &mut Window, cx: &mut App) -> Row {
    row(
        "usage-limits",
        "Provider usage",
        "Show how much of your Claude and Codex limits you have used, in the sidebar footer. Claude: kagan runs the installed `claude` for a moment to ask your usage. Codex: kagan reads Codex's sign-in file and asks chatgpt.com. Nothing is saved.",
        switch(
            "usage-limits",
            "Provider usage",
            on,
            window,
            cx,
            |on, _, cx| {
                set_flag(kg_domain::prefs::USAGE_LIMITS, on, cx);
            },
        ),
    )
}

pub(super) fn plugin_status_row(on: bool, window: &mut Window, cx: &mut App) -> Row {
    row(
        "plugin-status",
        "Plugin status",
        "Show items that plugins add to the activity strip. Off hides them all; each plugin can still be turned off in Installed.",
        switch(
            "plugin-status",
            "Plugin status",
            on,
            window,
            cx,
            |on, _, cx| {
                set_flag(kg_domain::prefs::PLUGIN_STATUS, on, cx);
            },
        ),
    )
}

pub(super) fn copy_on_select_row(on: bool, window: &mut Window, cx: &mut App) -> Row {
    row(
        "copy-on-select",
        "Copy on select",
        "Selecting text copies it, in a terminal and in a chat.",
        switch(
            "copy-on-select",
            "Copy on select",
            on,
            window,
            cx,
            |on, _, cx| {
                set_flag(kg_domain::prefs::TERMINAL_COPY_ON_SELECT, on, cx);
            },
        ),
    )
}

pub(super) fn links_row(on: bool, window: &mut Window, cx: &mut App) -> Row {
    row(
        "terminal-links",
        "Open links in the Browser tab",
        "Click a link in a thread with Cmd, or Ctrl off macOS, to open it in the Browser tab.",
        switch(
            "terminal-links",
            "Open links in the Browser tab",
            on,
            window,
            cx,
            |on, _, cx| {
                set_flag(kg_domain::prefs::TERMINAL_LINKS_BROWSER, on, cx);
            },
        ),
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
