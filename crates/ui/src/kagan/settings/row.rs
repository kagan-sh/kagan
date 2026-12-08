use crate::kagan::dispatch;
use gpui_kit::component::switch::Switch;
use gpui_kit::{AnyElement, App, ElementId, IntoElement, Role, SharedString, Window};
use kg_domain::Op;

use super::nav::Category;

use crate::kagan::controls::control;
use crate::ui_registry::Facts;

pub(super) struct Row {
    pub(super) id: SharedString,
    pub(super) title: SharedString,
    pub(super) note: SharedString,
    /// Words the search matches besides the title and note, such as a shortcut's keys.
    pub(super) keywords: SharedString,
    pub(super) note_content: Option<AnyElement>,
    /// Doors on the row's title line, at its right, such as the theme's two actions.
    pub(super) title_actions: Option<AnyElement>,
    /// A mark that stands before the title, such as a plugin's.
    pub(super) mark: Option<AnyElement>,
    pub(super) control: AnyElement,
    /// One fixed line at 36 points, with its note under it: the keyboard's list of keys.
    pub(super) line: Line,
    /// The row's menu, at its right end.
    pub(super) trailing: Option<AnyElement>,
    /// The whole title, for a row whose name kagan did not write and may be cut.
    pub(super) title_tip: Option<SharedString>,
    pub(super) wide: bool,
    pub(super) alias: Option<&'static str>,
    pub(super) bare: bool,
    pub(super) marked: bool,
}

/// The hover group a key row's line opens, so its `…` shows while the row is in use.
pub(super) const KEY_ROW: &str = "key-row";
/// The width a key row keeps for its `…`, so the keys never shift when it appears.
pub(super) const SLOT: f32 = 24.;

/// How a row is drawn: the settings title over its control, or one fixed line for a key.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Line {
    Text,
    Key,
}

impl Row {
    /// Whether the row answers a search query, which is already lowercase.
    pub(super) fn matches(&self, query: &str) -> bool {
        [&self.title, &self.note, &self.keywords]
            .iter()
            .any(|text| text.to_lowercase().contains(query))
    }
}

pub(super) struct Group {
    pub(super) key: SharedString,
    pub(super) title: SharedString,
    pub(super) rows: Vec<Row>,
    pub(super) headed: bool,
    pub(super) anchored: bool,
    pub(super) section: Category,
}

pub(super) fn row(id: &str, title: &str, note: &str, control: AnyElement) -> Row {
    Row {
        id: SharedString::from(format!("setting-row-{id}")),
        title: title.to_owned().into(),
        note: note.to_owned().into(),
        keywords: SharedString::default(),
        note_content: None,
        title_actions: None,
        mark: None,
        control,
        line: Line::Text,
        trailing: None,
        title_tip: None,
        wide: false,
        alias: None,
        bare: false,
        marked: false,
    }
}

pub(super) fn group(
    key: impl Into<SharedString>,
    title: impl Into<SharedString>,
    rows: Vec<Row>,
) -> Group {
    Group {
        key: key.into(),
        title: title.into(),
        rows,
        headed: false,
        anchored: false,
        section: Category::default(),
    }
}

pub(super) fn switch(
    id: &str,
    title: &str,
    on: bool,
    set: impl Fn(bool, &mut Window, &mut App) + 'static,
) -> AnyElement {
    control(
        id.to_owned(),
        Facts {
            role: Role::Switch,
            value: Some(if on { "on" } else { "off" }.into()),
            ..Facts::button(title)
        },
        Switch::new(ElementId::Name(format!("{id}-switch").into()))
            .checked(on)
            .on_click(move |checked: &bool, window, cx: &mut App| set(*checked, window, cx)),
    )
    .into_any_element()
}

pub(super) fn save(op: Op, cx: &mut App) {
    dispatch::logged(op, cx);
}
