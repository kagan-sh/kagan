use gpui::{Action, App, KeyBinding, KeyBindingContextPredicate};
use kg_core::expand_secondary;
use kg_domain::{KeyPlatform, Keymap};

pub(crate) fn chord_for(action: &str, keymap: &Keymap, platform: KeyPlatform) -> String {
    // An empty saved chord is a shortcut the person took the key off. A saved chord that does not
    // parse would panic when bound, and one a fixed key owns can never run, so both count as no
    // override; Settings says so on the row. A saved chord reads as kagan writes one, so
    // `secondary` is Ctrl+Shift and `primary` is Ctrl off macOS.
    if let Some(saved) = keymap.binding(action).filter(|saved| {
        saved.is_empty()
            || (saved
                .split_whitespace()
                .all(|key| crate::keys::parse_key(&expand_secondary(key, platform)).is_ok())
                && crate::keymap::fixed_owner(saved, platform).is_none())
    }) {
        return expand_secondary(saved, platform);
    }
    kg_core::default_chord(action, platform).unwrap_or_default()
}

// A binding for a key known only at run time, read the way this host spells it. GPUI's
// `KeyBinding::new` panics on a key it cannot parse, such as `secondary-` without a host. `None`
// binds in every context.
pub(crate) fn bind(
    key: &str,
    action: Box<dyn Action>,
    context: Option<&str>,
    cx: &App,
) -> Result<KeyBinding, String> {
    let context = context
        .map(KeyBindingContextPredicate::parse)
        .transpose()
        .map_err(|error| error.to_string())?;
    KeyBinding::load(key, action, context.map(Into::into), false, None, cx)
        .map_err(|error| error.to_string())
}
