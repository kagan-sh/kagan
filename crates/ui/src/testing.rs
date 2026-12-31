#![cfg(feature = "test")]

use std::collections::BTreeMap;

use gpui::{App, AppContext as _};
use kg_domain::{OpError, OpResult, PendingInteractionId};
use serde_json::Value;

use crate::HostClient;

/// One marked element in the window.
#[derive(Clone, Debug)]
pub struct ElementView {
    pub id: String,
    pub label: Option<String>,
    pub value: Option<String>,
    pub hint: Option<String>,
    pub disabled: Option<bool>,
    pub visible: bool,
}

/// The window's current marked elements.
#[must_use]
pub fn elements(cx: &mut App) -> Vec<ElementView> {
    let Some(handle) = crate::kagan::kagan_windows(cx).into_iter().next() else {
        return Vec::new();
    };
    cx.update_window(handle, |_, window, cx| {
        crate::ui_dispatch::render_frame(window, cx);
        crate::ui_registry::snapshots(window)
            .into_iter()
            .filter_map(|element| {
                let id = element.path.last()?;
                Some(ElementView {
                    id: format!("{id:?}"),
                    label: element.label.map(|value| value.to_string()),
                    value: element.value.map(|value| value.to_string()),
                    hint: element.hint.map(|value| value.to_string()),
                    disabled: element.disabled,
                    visible: element.visible,
                })
            })
            .collect()
    })
    .unwrap_or_default()
}

/// Clicks one marked element in the first Kagan window.
///
/// # Errors
///
/// When the window or the element is missing or ambiguous.
pub fn click(cx: &mut App, name: &str) -> Result<(), OpError> {
    let Some(handle) = crate::kagan::kagan_windows(cx).into_iter().next() else {
        return Err(OpError::NotFound("no window".into()));
    };
    let id = gpui::ElementId::Name(gpui::SharedString::from(name.to_owned()));
    cx.update_window(handle, |_, window, cx| {
        crate::ui_dispatch::click_within(window, &id, None, cx)
    })
    .map_err(|_| OpError::NotFound("window closed".into()))?
}

/// The shown terminal's text as the window last received it.
#[must_use]
pub fn terminal_text(cx: &App) -> Option<String> {
    let (_, kagan) = crate::kagan::front(cx)?;
    let grid = kagan.read(cx).testing_grid(cx)?;
    let mut text = String::new();
    for (index, line) in grid.lines.iter().enumerate() {
        text.extend(line.iter().map(|cell| cell.c));
        if !grid.wrapped.get(index).copied().unwrap_or(false) {
            text.push('\n');
        }
    }
    Some(text)
}

/// Answers a standalone approval through the real person capability and signed receipt.
pub fn answer_standalone(
    client: &HostClient,
    interaction_id: PendingInteractionId,
    option_id: String,
    cx: &mut App,
) -> gpui::Task<Result<OpResult, OpError>> {
    let action = crate::kagan::test_person_action();
    client.answer_standalone(interaction_id, option_id, action, cx)
}

/// Answers a thread question through the real person capability and signed receipt.
pub fn answer(
    client: &HostClient,
    thread_id: &kg_domain::ThreadId,
    interaction_id: PendingInteractionId,
    option_id: String,
    fields: BTreeMap<String, Value>,
    cx: &mut App,
) -> gpui::Task<Result<OpResult, OpError>> {
    let action = crate::kagan::test_person_action();
    client.answer(thread_id, interaction_id, option_id, fields, action, cx)
}

/// Approves or declines a project setup script through the person capability.
pub fn approve_setup(
    client: &HostClient,
    project_id: kg_domain::ProjectId,
    hash: &str,
    run: bool,
    cx: &mut App,
) -> gpui::Task<Result<(), OpError>> {
    let action = crate::kagan::test_person_action();
    client.approve_setup(project_id, hash, run, action, cx)
}
