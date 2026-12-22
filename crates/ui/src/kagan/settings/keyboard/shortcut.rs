use crate::kagan::settings::Kagan;
use gpui::{
    AnyElement, Context, ElementId, IntoElement as _, Keystroke, ParentElement as _, Styled as _,
    Window, div,
};
use kg_domain::KeymapAction;
use std::collections::BTreeMap;

#[derive(Clone, Copy)]
pub(super) enum Recording<'a> {
    Off,
    Start,
    Next(&'a str),
}

pub(super) enum Save {
    Key(String),
    Remove,
    Take { key: String, owner: String },
}

pub(super) struct Shortcut {
    pub(super) target: KeymapAction,
    pub(super) id: String,
    pub(super) title: String,
    pub(super) keys: Vec<Keystroke>,
    pub(super) changed: bool,
    pub(super) fixed: Option<String>,
    pub(super) shadowed: Vec<String>,
}

pub(super) type Labels = BTreeMap<String, String>;

pub(super) fn label(labels: &Labels, action: &str) -> String {
    labels
        .get(action)
        .cloned()
        .unwrap_or_else(|| action.to_owned())
}

pub(in crate::kagan::settings) fn button(
    id: &str,
    name: &str,
    label: &str,
    window: &mut Window,
    cx: &mut Context<Kagan>,
    act: impl Fn(&mut Kagan, &mut Window, &mut Context<Kagan>) + 'static,
) -> AnyElement {
    let control_id = format!("shortcut-{id}-{name}");
    // The button holds the one handle the wrapper reports, so the page knows where the keyboard
    // is and `reveal_focus` finds the bounds of the control it reached.
    let scope = window
        .use_keyed_state(
            ElementId::Name(format!("{control_id}-focus").into()),
            cx,
            |_, cx| cx.focus_handle(),
        )
        .read(cx)
        .clone();
    div()
        .flex_shrink_0()
        .child(
            crate::design::Button::quiet(control_id, label.to_owned())
                .focus(&scope)
                .on_click(cx.listener(move |this, _, window, cx| act(this, window, cx))),
        )
        .into_any_element()
}
