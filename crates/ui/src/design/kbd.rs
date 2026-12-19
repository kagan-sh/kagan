use gpui::{
    App, IntoElement, Keystroke, ParentElement as _, RenderOnce, SharedString, Styled as _, Window,
    div, px, relative,
};
use kg_kit::component::ActiveTheme as _;

use super::{TypeScale as _, radius};

#[cfg(target_os = "macos")]
const SEPARATOR: &str = "";
#[cfg(not(target_os = "macos"))]
const SEPARATOR: &str = "+";

#[derive(IntoElement, Clone)]
pub(crate) struct Kbd {
    stroke: Keystroke,
    label: Option<SharedString>,
}

impl Kbd {
    pub(crate) fn new(stroke: Keystroke) -> Self {
        Self {
            stroke,
            label: None,
        }
    }

    pub(crate) fn label(label: impl Into<SharedString>) -> Self {
        Self {
            stroke: Keystroke::default(),
            label: Some(label.into()),
        }
    }

    pub(crate) fn format(key: &Keystroke) -> String {
        let mut parts = Vec::with_capacity(4);
        modifiers(key, &mut parts);
        let mut out = parts.join(SEPARATOR);
        if !parts.is_empty() {
            out.push_str(SEPARATOR);
        }
        out.push_str(&key_name(key.key.as_str()));
        out
    }
}

fn modifiers(key: &Keystroke, parts: &mut Vec<&'static str>) {
    #[cfg(target_os = "macos")]
    {
        if key.modifiers.function {
            parts.push("fn");
        }
        if key.modifiers.control {
            parts.push("⌃");
        }
        if key.modifiers.alt {
            parts.push("⌥");
        }
        if key.modifiers.shift {
            parts.push("⇧");
        }
        if key.modifiers.platform {
            parts.push("⌘");
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        if key.modifiers.function {
            parts.push("Fn");
        }
        if key.modifiers.control {
            parts.push("Ctrl");
        }
        if key.modifiers.alt {
            parts.push("Alt");
        }
        if key.modifiers.shift {
            parts.push("Shift");
        }
        if key.modifiers.platform {
            parts.push("Win");
        }
    }
}

fn key_name(key: &str) -> String {
    #[cfg(target_os = "macos")]
    if let Some(glyph) = mac_key(key) {
        return glyph.to_owned();
    }
    #[cfg(not(target_os = "macos"))]
    if let Some(word) = other_key(key) {
        return word.to_owned();
    }
    let mut chars = key.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

#[cfg(target_os = "macos")]
fn mac_key(key: &str) -> Option<&'static str> {
    Some(match key {
        "ctrl" => "⌃",
        "alt" => "⌥",
        "shift" => "⇧",
        "cmd" => "⌘",
        "space" => "Space",
        "backspace" | "delete" => "⌫",
        "escape" => "⎋",
        "enter" => "⏎",
        "pagedown" => "Page Down",
        "pageup" => "Page Up",
        "left" => "←",
        "right" => "→",
        "up" => "↑",
        "down" => "↓",
        _ => return None,
    })
}

#[cfg(not(target_os = "macos"))]
fn other_key(key: &str) -> Option<&'static str> {
    Some(match key {
        "ctrl" => "Ctrl",
        "alt" => "Alt",
        "shift" => "Shift",
        "cmd" => "Win",
        "escape" => "Esc",
        "pagedown" => "Page Down",
        "pageup" => "Page Up",
        _ => return None,
    })
}

impl RenderOnce for Kbd {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let text = self
            .label
            .unwrap_or_else(|| SharedString::from(Self::format(&self.stroke)));
        div()
            .text_color(cx.theme().muted_foreground)
            .bg(cx.theme().tokens.muted)
            .py(px(2.))
            .px(px(4.))
            .min_w(px(20.))
            .flex()
            .items_center()
            .justify_center()
            .text_center()
            .rounded(px(radius(cx) / 2.))
            .line_height(relative(1.))
            .type_caption(cx)
            .whitespace_normal()
            .flex_shrink_0()
            .child(text)
    }
}
