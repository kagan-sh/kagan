use crate::design::{self, Diamond, FOCUS_WIDTH, Glyph as SealGlyph, SpaceStep, fixed};
use crate::theme::Tone;
use gpui::FontWeight;
use kg_domain::{Color, Palette};
use kg_kit::component::IconName;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Primary,
    Secondary,
    Quiet,
    Link,
}

impl Kind {
    pub(super) const ALL: [Self; 4] = [Self::Primary, Self::Secondary, Self::Quiet, Self::Link];

    pub(super) fn id(self) -> &'static str {
        match self {
            Self::Primary => "primary",
            Self::Secondary => "secondary",
            Self::Quiet => "quiet",
            Self::Link => "link",
        }
    }

    pub(super) fn build(self, id: &str, label: &str) -> design::Button {
        match self {
            Self::Primary => design::Button::primary(id, label),
            Self::Secondary => design::Button::secondary(id, label),
            Self::Quiet => design::Button::quiet(id, label),
            Self::Link => design::Button::link(id, label),
        }
    }

    pub(super) fn normal_id(self) -> String {
        format!("design-button-{}-normal", self.id())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum IconKind {
    Quiet,
    Primary,
    Secondary,
}

impl IconKind {
    pub(super) const ALL: [Self; 3] = [Self::Quiet, Self::Primary, Self::Secondary];

    pub(super) fn id(self) -> &'static str {
        match self {
            Self::Quiet => "quiet",
            Self::Primary => "primary",
            Self::Secondary => "secondary",
        }
    }

    pub(super) fn build(self, id: &str) -> design::IconButton {
        match self {
            Self::Quiet => design::IconButton::new(id, IconName::Ellipsis, "Thread actions"),
            Self::Primary => design::IconButton::primary(id, IconName::ArrowUp, "Send"),
            Self::Secondary => {
                design::IconButton::secondary(id, IconName::Ellipsis, "Thread actions")
            }
        }
    }

    pub(super) fn normal_id(self) -> String {
        format!("design-icon-button-{}", self.id())
    }
}

pub(super) const TYPES: [(&str, &str, &str, FontWeight); 5] = [
    ("caption", "Caption", "11 px", FontWeight::NORMAL),
    ("body", "Body", "13 px", FontWeight::NORMAL),
    ("title", "Title", "15 px", FontWeight::SEMIBOLD),
    ("display", "Display", "28 px", FontWeight::NORMAL),
    (
        "semibold",
        "Semibold",
        "13 px semibold",
        FontWeight::SEMIBOLD,
    ),
];

pub(super) const SPACES: [(&str, SpaceStep); 6] = [
    ("xs", SpaceStep::Xs),
    ("sm", SpaceStep::Sm),
    ("md", SpaceStep::Md),
    ("lg", SpaceStep::Lg),
    ("xl", SpaceStep::Xl),
    ("xxl", SpaceStep::Xxl),
];

pub(super) const RADII: [(&str, &str); 3] = [
    ("row", "design-radius-row"),
    ("button", "design-radius-button"),
    ("card", "design-radius-card"),
];

type PaletteSlot = (&'static str, fn(&Palette) -> Color);

pub(super) const PALETTE: [PaletteSlot; 16] = [
    ("bg", |p| p.bg),
    ("sky", Palette::sky),
    ("surface", |p| p.surface),
    ("raised", |p| p.raised),
    ("hover", |p| p.hover.unwrap_or(p.raised)),
    ("ink", |p| p.ink),
    ("muted", |p| p.muted),
    ("line", |p| p.line),
    ("accent", |p| p.accent),
    ("action", |p| p.action.unwrap_or(p.ink)),
    ("primaryForeground", |p| p.primary_foreground),
    ("working", |p| p.working),
    ("needs", |p| p.needs),
    ("failed", |p| p.failed),
    ("idle", |p| p.idle),
    ("added", Palette::added),
];

pub(super) const ALPHAS: [(&str, f32); 12] = [
    ("faint", design::alpha::FAINT),
    ("shown", design::alpha::SHOWN),
    ("dragged", design::alpha::DRAGGED),
    ("fold", design::alpha::FOLD),
    ("tint", design::alpha::TINT),
    ("gutter-tint", design::alpha::GUTTER_TINT),
    ("word-tint", design::alpha::WORD_TINT),
    ("halo", design::alpha::HALO),
    ("banner-fill", design::alpha::BANNER_FILL),
    ("banner-edge", design::alpha::BANNER_EDGE),
    ("cursor-rest", design::alpha::CURSOR_REST),
    ("dim-text", design::alpha::DIM_TEXT),
];

pub(super) const FIXED_TOKENS: [(&str, &str, &str, f32); 14] = [
    (
        "design-fixed-gap-tight",
        "Fixed gap-tight",
        "gap-tight",
        fixed::GAP_TIGHT,
    ),
    (
        "design-fixed-gap-icon",
        "Fixed gap-icon",
        "gap-icon",
        fixed::GAP_ICON,
    ),
    (
        "design-fixed-segment-item",
        "Fixed segment-item",
        "segment-item",
        fixed::SEGMENT_ITEM,
    ),
    (
        "design-fixed-child-indent",
        "Fixed child-indent",
        "child-indent",
        fixed::CHILD_INDENT,
    ),
    (
        "design-fixed-bar-height",
        "Fixed bar-height",
        "bar-height",
        fixed::BAR_HEIGHT,
    ),
    (
        "design-fixed-traffic-light-inset",
        "Fixed traffic-light-inset",
        "traffic-light-inset",
        fixed::TRAFFIC_LIGHT_INSET,
    ),
    (
        "design-fixed-form-control-height",
        "Fixed form-control-height",
        "form-control-height",
        fixed::FORM_CONTROL_HEIGHT,
    ),
    (
        "design-fixed-empty-mark",
        "Fixed empty-mark",
        "empty-mark",
        fixed::EMPTY_MARK,
    ),
    (
        "design-fixed-empty-line",
        "Fixed empty-line",
        "empty-line",
        fixed::EMPTY_LINE,
    ),
    ("design-fixed-pill", "Fixed pill", "pill", fixed::PILL),
    ("design-fixed-tool", "Fixed tool", "tool", fixed::TOOL),
    (
        "design-fixed-rule-height",
        "Fixed rule-height",
        "rule-height",
        fixed::RULE_HEIGHT,
    ),
    (
        "design-fixed-kind-column",
        "Fixed kind-column",
        "kind-column",
        fixed::KIND_COLUMN,
    ),
    (
        "design-focus-width",
        "Focus width",
        "focus-width",
        FOCUS_WIDTH,
    ),
];

pub(super) const ROW_STATES: [(&str, &str, bool, bool, bool); 5] = [
    ("rest", "A thread at rest", false, false, false),
    ("hover", "A hovered thread", false, false, true),
    ("selected", "The chosen thread", true, false, false),
    ("focused", "A focused thread", false, true, false),
    (
        "long",
        "A title long enough that the row has to end it with an ellipsis, not a jump",
        false,
        false,
        false,
    ),
];

pub(super) const MARKS: [(&str, Tone, SealGlyph, &str); 5] = [
    (
        "idle",
        Tone::Idle,
        SealGlyph::Agent("agents/claude.svg"),
        "Claude Code",
    ),
    (
        "working",
        Tone::Busy,
        SealGlyph::Agent("agents/claude.svg"),
        "Claude Code",
    ),
    (
        "needs",
        Tone::Needs,
        SealGlyph::Agent("agents/codex.svg"),
        "Codex",
    ),
    (
        "failed",
        Tone::Failed,
        SealGlyph::Agent("agents/copilot.svg"),
        "GitHub Copilot CLI",
    ),
    ("ended", Tone::Ended, SealGlyph::Terminal, "Terminal"),
];

pub(super) const DIAMONDS: [(&str, Diamond); 3] = [
    ("ran", Diamond::Ran),
    ("failed", Diamond::Failed),
    ("next", Diamond::Next),
];

pub(super) const MERIDIAN_TICKS: [f32; 3] = [0.18, 0.46, 0.74];

pub(super) const MERIDIAN_LEDGER: [(&str, bool, &str, bool); 3] = [
    ("09:41", true, "question 1", false),
    ("09:42", false, "answer 1", true),
    ("09:44", true, "question 2", false),
];
