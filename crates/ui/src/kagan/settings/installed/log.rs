use gpui::{
    Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    Styled as _, div,
};
use kg_domain::PluginId;
use kg_kit::component::{ActiveTheme as _, v_flex};

use crate::kagan::settings::Kagan;
use crate::kagan::settings::row::{Row, row};
use crate::theme::TypeScale as _;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

// The host writes one JSON object per line. A person reads `<local time> <level> <message>`, and any
// line that is not one of those records stays as it was written.
fn lines(text: &str) -> String {
    text.lines().map(line).collect::<Vec<_>>().join("\n")
}

fn line(line: &str) -> String {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(line) else {
        return line.to_owned();
    };
    let (Some(level), Some(message)) = (
        value.get("level").and_then(serde_json::Value::as_str),
        value.get("message").and_then(serde_json::Value::as_str),
    ) else {
        return line.to_owned();
    };
    let clock = value
        .get("at")
        .and_then(serde_json::Value::as_i64)
        .and_then(|at| jiff::Timestamp::from_millisecond(at).ok())
        .map(|time| {
            time.to_zoned_datetime(jiff::tz::TimeZone::system())
                .strftime("%H:%M:%S")
                .to_string()
        });
    match clock {
        Some(clock) => format!("{clock} {level} {message}"),
        None => format!("{level} {message}"),
    }
}

pub(super) fn log_row(id: &PluginId, text: &str, cx: &mut Context<Kagan>) -> Row {
    let shown = lines(text);
    let body = if shown.is_empty() {
        div()
            .type_caption(cx)
            .text_color(cx.theme().muted_foreground)
            .child("No log lines yet.")
            .into_any_element()
    } else {
        v_flex()
            .gap(gpui::px(crate::design::fixed::GAP_TIGHT))
            .children(
                shown
                    .lines()
                    .map(|line| div().type_caption(cx).child(line.to_owned())),
            )
            .into_any_element()
    };
    let body = div()
        .id(ElementId::Name(format!("plugin-log-{}", id.0).into()))
        .ui_observe_as(Facts {
            role: Role::Label,
            value: Some(shown.into()),
            ..Facts::button("Recent log")
        })
        .child(body)
        .into_any_element();
    Row {
        wide: true,
        ..row(
            "log",
            "Recent log",
            "The last lines this plugin wrote.",
            body,
        )
    }
}
