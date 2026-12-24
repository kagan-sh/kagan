use crate::updater::Updater;
use gpui::{App, IntoElement, ParentElement as _, Styled as _, Window, px};
use kg_domain::{InstallKind, Op, PreferenceOp, UpdateState};
use kg_kit::component::{h_flex, v_flex};
use serde_json::json;

use super::Kagan;
use super::row::{Group, group as row_group, row, save, switch};
use crate::design;

fn install_line(kind: InstallKind) -> &'static str {
    match kind {
        InstallKind::Homebrew => "Installed with Homebrew.",
        InstallKind::Other => "Built from source.",
        InstallKind::App | InstallKind::Installer | InstallKind::AppImage => {
            "Installed from the installer."
        }
    }
}

pub(super) fn group(kagan: &Kagan, window: &mut Window, cx: &mut App) -> Group {
    let automatic = kagan.prefs.read(cx).update_check;
    let updater = Updater::global(cx).read(cx);
    let status = match updater.state() {
        UpdateState::Unchecked => "Not checked yet.".to_owned(),
        UpdateState::Checking => "Checking…".to_owned(),
        UpdateState::Current => "This is the newest version.".to_owned(),
        UpdateState::Available { version, .. } => format!("kagan {version} is available."),
        UpdateState::Failed { reason } => format!("Could not check: {reason}"),
        UpdateState::Downloading { .. } | UpdateState::Ready { .. } => {
            crate::kagan::update::progress_sentence(&updater.state()).unwrap_or_default()
        }
    };
    let state = v_flex()
        .child(install_line(updater.kind()))
        .child(status)
        .into_any_element();
    let busy = matches!(
        updater.state(),
        UpdateState::Checking | UpdateState::Downloading { .. }
    );
    let mut check = design::Button::secondary("update-check-now", "Check now")
        .on_click(|_, _, cx| crate::kagan::update::check(cx));
    if busy {
        check = check.disabled("Checking for updates");
    }
    let mut actions = h_flex()
        .items_center()
        .gap(px(design::space(design::SpaceStep::Sm, cx)))
        .child(check);
    if matches!(
        updater.state(),
        UpdateState::Available { .. } | UpdateState::Ready { .. }
    ) {
        actions = actions.child(
            design::Button::primary("update-open", "Review update…")
                .on_click(|_, window, cx| crate::kagan::update::open_update(window, cx)),
        );
    }
    let mut group = row_group(
        "this-copy",
        "This copy",
        vec![
            super::row::Row {
                note_content: Some(state),
                ..row(
                    "update-version",
                    &format!("Version {}", updater.version()),
                    install_line(updater.kind()),
                    actions.into_any_element(),
                )
            },
            row(
                "update-check",
                "Check automatically",
                "Off by default. On, kagan asks GitHub for the newest release at launch and once a day. Check now always works.",
                switch(
                    "update-check",
                    "Check automatically",
                    automatic,
                    window,
                    cx,
                    |on, _, cx| {
                        save(
                            Op::Preference(PreferenceOp::Set {
                                key: kg_domain::prefs::UPDATE_CHECK.into(),
                                value: json!(on),
                            }),
                            cx,
                        );
                    },
                ),
            ),
        ],
    );
    group.headed = true;
    group
}
