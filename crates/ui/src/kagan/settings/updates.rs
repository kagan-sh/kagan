use gpui_kit::component::button::Button;
use gpui_kit::component::{Disableable as _, Sizable as _, h_flex};
use gpui_kit::{App, IntoElement, ParentElement as _};
use kg_core::Updater;
use kg_domain::{Op, PreferenceOp, UpdateState};
use serde_json::json;

use super::Kagan;
use super::row::{Group, group as row_group, row, save, switch};
use crate::kagan::controls::control;
use crate::ui_registry::Facts;

// The words `kg update status` prints for how this copy was installed.
fn install_kind(kind: kg_domain::InstallKind) -> &'static str {
    match kind {
        kg_domain::InstallKind::App => "app",
        kg_domain::InstallKind::Homebrew => "homebrew",
        kg_domain::InstallKind::Installer => "installer",
        kg_domain::InstallKind::AppImage => "app-image",
        kg_domain::InstallKind::Other => "other",
    }
}

pub(super) fn group(kagan: &Kagan, cx: &App) -> Group {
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
    let version = row(
        "update-version",
        &format!(
            "kagan {} · {}",
            updater.version(),
            install_kind(updater.kind())
        ),
        &status,
        h_flex().child(check).into_any_element(),
    );
    row_group(
        "updates",
        "Updates",
        vec![
            version,
            row(
                "update-check",
                "Check automatically",
                "Off by default. On, kagan asks GitHub for the newest release at launch and once a day. Check now always works.",
                switch(
                    "update-check",
                    "Check automatically",
                    automatic,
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
    )
}
