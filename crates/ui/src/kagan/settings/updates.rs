use gpui_kit::component::button::Button;
use gpui_kit::component::{Disableable as _, Sizable as _, v_flex};
use gpui_kit::{App, IntoElement, ParentElement as _, Window, div};
use kg_core::Updater;
use kg_domain::{InstallKind, Op, PreferenceOp, UpdateState};
use serde_json::json;

use super::Kagan;
use super::row::{Group, group as row_group, row, save, switch};
use crate::kagan::controls::control;
use crate::ui_registry::Facts;

// How this copy was installed, in words a person who did not build kagan understands.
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
            super::super::update::progress_sentence(updater.state()).unwrap_or_default()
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
    let check = control(
        "update-check-now",
        Facts {
            disabled: busy,
            ..Facts::button("Check now")
        },
        Button::new("update-check-now-button")
            .small()
            .outline()
            .label("Check now")
            .disabled(busy)
            .on_click(|_, _, cx| super::super::update::check(cx)),
    );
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
                    div().child(check).into_any_element(),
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
