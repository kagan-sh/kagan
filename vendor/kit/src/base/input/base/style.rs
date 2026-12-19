use gpui::Hsla;

use crate::base::SemanticThemeTokens;

/// Application-owned colors consumed by input painting.
#[derive(Clone, Default)]
pub struct InputStyle {
    pub muted_foreground: Hsla,
    pub selection: Hsla,
    pub caret: Hsla,
    pub error: Hsla,
    pub invisible: Option<Hsla>,
}

impl InputStyle {
    /// Fills in every color that was left unset, from the active palette.
    pub fn resolved(&self, tokens: &SemanticThemeTokens) -> Self {
        let colors = &tokens.colors;
        let unset = |value: Hsla| value.a == 0.;
        let or = |value: Hsla, fallback: Hsla| if unset(value) { fallback } else { value };

        Self {
            muted_foreground: or(self.muted_foreground, colors.muted_foreground),
            selection: or(self.selection, colors.selection),
            caret: or(self.caret, colors.foreground),
            error: or(self.error, colors.destructive),
            invisible: self.invisible,
        }
    }
}
