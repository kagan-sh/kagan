use std::borrow::Cow;

use gpui::{AssetSource, Hsla, IntoElement, SharedString, Styled, img, px, svg};

const MARK_BLACK: &str = "brand/kagan-mark-black.svg";
const MARK_WHITE: &str = "brand/kagan-mark-white.svg";
const MARK_RINGS: &str = "brand/kagan-mark-rings.svg";
const WORDMARK_BLACK: &str = "brand/kagan-logo-black.svg";
const WORDMARK_WHITE: &str = "brand/kagan-logo-white.svg";
const APP_ICON: &str = "brand/png/kagan-app-icon-256.png";
pub const SEAL_WORKING: &str = "brand/seal-working.svg";
pub const SEAL_FAILED: &str = "brand/seal-failed.svg";
pub const SEAL_ENDED: &str = "brand/seal-ended.svg";

/// The welcome mark: the kg outline filled with concentric engraved rings.
#[must_use]
pub fn ringed_mark(color: Hsla, size: f32) -> impl IntoElement {
    svg().path(MARK_RINGS).size(px(size)).text_color(color)
}

#[must_use]
pub fn app_icon(size: f32) -> impl IntoElement {
    img(APP_ICON).size(px(size))
}

const BRAND: &[(&str, &[u8])] = &[
    (
        MARK_BLACK,
        include_bytes!("../../../assets/brand/kagan-mark-black.svg"),
    ),
    (
        MARK_WHITE,
        include_bytes!("../../../assets/brand/kagan-mark-white.svg"),
    ),
    (
        MARK_RINGS,
        include_bytes!("../../../assets/brand/kagan-mark-rings.svg"),
    ),
    (
        SEAL_WORKING,
        include_bytes!("../../../assets/brand/seal-working.svg"),
    ),
    (
        SEAL_FAILED,
        include_bytes!("../../../assets/brand/seal-failed.svg"),
    ),
    (
        SEAL_ENDED,
        include_bytes!("../../../assets/brand/seal-ended.svg"),
    ),
    (
        WORDMARK_BLACK,
        include_bytes!("../../../assets/brand/kagan-logo-black.svg"),
    ),
    (
        WORDMARK_WHITE,
        include_bytes!("../../../assets/brand/kagan-logo-white.svg"),
    ),
    (
        APP_ICON,
        include_bytes!("../../../assets/brand/png/kagan-app-icon-256.png"),
    ),
    (
        "agents/claude.svg",
        include_bytes!("../../../assets/agents/claude.svg"),
    ),
    (
        "agents/codex.svg",
        include_bytes!("../../../assets/agents/codex.svg"),
    ),
    (
        "agents/copilot.svg",
        include_bytes!("../../../assets/agents/copilot.svg"),
    ),
    (
        "agents/grok.svg",
        include_bytes!("../../../assets/agents/grok.svg"),
    ),
    (
        "agents/kimi.svg",
        include_bytes!("../../../assets/agents/kimi.svg"),
    ),
    (
        "agents/opencode.svg",
        include_bytes!("../../../assets/agents/opencode.svg"),
    ),
    (
        "agents/antigravity.svg",
        include_bytes!("../../../assets/agents/antigravity.svg"),
    ),
    (
        "marks/run.svg",
        include_bytes!("../../../assets/marks/run.svg"),
    ),
    (
        "marks/run-failed.svg",
        include_bytes!("../../../assets/marks/run-failed.svg"),
    ),
    (
        "marks/next.svg",
        include_bytes!("../../../assets/marks/next.svg"),
    ),
];

#[derive(Clone, Copy, Debug, Default)]
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        if let Some(bytes) = brand_bytes(path) {
            return Ok(Some(Cow::Borrowed(bytes)));
        }
        kg_kit::icons::AllAssets.load(path)
    }

    fn list(&self, path: &str) -> gpui::Result<Vec<SharedString>> {
        let mut paths = kg_kit::icons::AllAssets.list(path)?;
        for (name, _) in BRAND {
            if name.starts_with(path) {
                paths.push((*name).into());
            }
        }
        paths.sort();
        paths.dedup();
        Ok(paths)
    }
}

fn brand_bytes(path: &str) -> Option<&'static [u8]> {
    BRAND
        .iter()
        .find(|(name, _)| *name == path)
        .map(|(_, bytes)| *bytes)
}
