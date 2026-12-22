use crate::kagan::dispatch;
use gpui::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use kg_domain::Op;
use kg_kit::component::ActiveTheme as _;

use crate::kagan::settings::nav::state::Category;

use crate::kagan::controls::reported;
use crate::kagan::settings::state::{ActivateItem, ITEM};
use crate::ui_registry::Facts;
use kg_domain::PreferenceOp;
use serde_json::json;

pub(super) struct Row {
    pub(super) id: SharedString,
    pub(super) title: SharedString,
    pub(super) note: SharedString,
    pub(super) keywords: SharedString,
    pub(super) note_content: Option<AnyElement>,
    pub(super) title_actions: Option<AnyElement>,
    pub(super) mark: Option<AnyElement>,
    pub(super) control: AnyElement,
    pub(super) line: Line,
    pub(super) trailing: Option<AnyElement>,
    pub(super) title_tip: Option<SharedString>,
    pub(super) wide: bool,
    pub(super) alias: Option<&'static str>,
    pub(super) bare: bool,
    pub(super) marked: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Line {
    Text,
    Key,
}

impl Row {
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

// A settings row's switch. The kit's Switch cannot be given a focus handle, so the switch's frame
// is the Tab stop: it reports its focus to the tree, toggles on Enter or Space, and draws the
// `ring` band outside the track while the keyboard is on it.
pub(super) fn switch(
    id: &str,
    title: &str,
    on: bool,
    window: &mut Window,
    cx: &mut App,
    set: impl Fn(bool, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let focus = crate::design::tab_stop(window, cx, format!("{id}-switch-focus"));
    let ring = crate::design::FOCUS_WIDTH;
    let ring_color = cx.theme().ring;
    let set = std::rc::Rc::new(set);
    let clicked = set.clone();
    reported(
        id.to_owned(),
        Facts {
            role: Role::Switch,
            value: Some(if on { "on" } else { "off" }.into()),
            focus: Some(focus.clone()),
            ..Facts::button(title)
        },
        div()
            .id(ElementId::Name(format!("{id}-switch-frame").into()))
            .track_focus(&focus)
            .p(px(ring))
            .m(px(-ring))
            .border(px(crate::design::FOCUS_WIDTH))
            .border_color(cx.theme().transparent)
            .rounded_full()
            .focus_visible(move |frame| frame.border_color(ring_color))
            .role(Role::Switch)
            .aria_label(title)
            .key_context(ITEM)
            .on_action(move |_: &ActivateItem, window, cx| set(!on, window, cx))
            .on_click(move |_, window, cx| clicked(!on, window, cx))
            .child(crate::design::popover::switch(
                if on {
                    crate::design::popover::Switch::On
                } else {
                    crate::design::popover::Switch::Off
                },
                cx,
            )),
    )
    .into_any_element()
}

pub(super) fn save(op: Op, cx: &mut App) {
    dispatch::logged(op, cx);
}

pub(super) fn set_flag(key: &str, on: bool, cx: &mut App) {
    save(
        Op::Preference(PreferenceOp::Set {
            key: key.into(),
            value: json!(on),
        }),
        cx,
    );
}
