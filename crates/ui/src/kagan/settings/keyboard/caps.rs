use gpui_kit::Keystroke;

use crate::design::Keycap;

// Each key of a chord, in the order the person presses them.
pub(super) fn caps(id: &str, strokes: &[Keystroke]) -> Vec<Keycap> {
    strokes
        .iter()
        .enumerate()
        .map(|(at, stroke)| {
            Keycap::new(
                format!("shortcut-{id}-{at}"),
                gpui_kit::component::kbd::Kbd::format(stroke),
            )
        })
        .collect()
}

pub(super) fn parse(key: &str) -> Vec<Keystroke> {
    key.split_whitespace()
        .filter_map(|key| kg_core::parse_key(key).ok())
        .collect()
}

pub(super) fn taken(key: &str, by: &str) -> String {
    format!(
        "{} is used by {by}.",
        crate::kagan::controls::keys_text(&parse(key))
    )
}
