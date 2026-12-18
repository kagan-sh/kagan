use std::{ops::Range, panic::Location};

use gpui::{
    App, ElementId, HighlightStyle, InteractiveElement as _, IntoElement, ParentElement,
    RenderOnce, SharedString, StatefulInteractiveElement as _, StyleRefinement, Styled, StyledText,
    Window, div, prelude::FluentBuilder, rems,
};

use crate::base::{LayoutDirection, LogicalStyledExt as _};
use crate::base::{TestSupportExt as _, TestTextExt as _};

use crate::component::{ActiveTheme, StyledExt};

const MASKED: &'static str = "•";

/// Represents the type of match for highlighting text in a label.
#[derive(Clone)]
pub enum HighlightsMatch {
    Prefix(SharedString),
    Full(SharedString),
}

impl HighlightsMatch {
    pub fn as_str(&self) -> &str {
        match self {
            Self::Prefix(s) => s.as_str(),
            Self::Full(s) => s.as_str(),
        }
    }

    #[inline]
    pub fn is_prefix(&self) -> bool {
        matches!(self, Self::Prefix(_))
    }
}

impl From<&str> for HighlightsMatch {
    fn from(value: &str) -> Self {
        Self::Full(value.to_string().into())
    }
}

impl From<String> for HighlightsMatch {
    fn from(value: String) -> Self {
        Self::Full(value.into())
    }
}

impl From<SharedString> for HighlightsMatch {
    fn from(value: SharedString) -> Self {
        Self::Full(value)
    }
}

/// A text label element with optional secondary text, masking, and highlighting capabilities.
///
/// A label is exposed to assistive technology as a `Label` node whose value is
/// its text, so a screen reader can read it. A masked or empty label has no
/// node.
#[derive(IntoElement)]
pub struct Label {
    id: ElementId,
    style: StyleRefinement,
    label: SharedString,
    secondary: Option<SharedString>,
    masked: bool,
    highlights_text: Option<HighlightsMatch>,
}

impl Label {
    /// Create a new label with the main label.
    ///
    /// The label's id defaults to this call site, which is unique wherever one
    /// line builds one label. See [`Label::id`] for labels built in a loop.
    #[track_caller]
    pub fn new(label: impl Into<SharedString>) -> Self {
        let label: SharedString = label.into();
        Self {
            id: ElementId::CodeLocation(*Location::caller()),
            style: Default::default(),
            label,
            secondary: None,
            masked: false,
            highlights_text: None,
        }
    }

    /// Set the label's element id, replacing the default taken from where
    /// [`Label::new`] was called.
    ///
    /// Pass one where a single `Label::new` renders several labels as
    /// siblings, such as in a loop: they share the default id, so assistive
    /// technology gets only the first of them, and GPUI's debug builds panic
    /// on the duplicate while it is connected. The id must be unique among
    /// those siblings. Labels under parents that have their own ids, like the
    /// rows of a `List`, are already distinct.
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = id.into();
        self
    }

    /// Set the secondary text for the label,
    /// the secondary text will be displayed after the label text with `muted` color.
    pub fn secondary(mut self, secondary: impl Into<SharedString>) -> Self {
        self.secondary = Some(secondary.into());
        self
    }

    /// Set whether to mask the label text.
    pub fn masked(mut self, masked: bool) -> Self {
        self.masked = masked;
        self
    }

    /// Set for matching text to highlight in the label.
    pub fn highlights(mut self, text: impl Into<HighlightsMatch>) -> Self {
        self.highlights_text = Some(text.into());
        self
    }

    fn full_text(&self) -> SharedString {
        match &self.secondary {
            Some(secondary) => format!("{} {}", self.label, secondary).into(),
            None => self.label.clone(),
        }
    }

    fn highlight_ranges(&self, full_text: &str) -> Vec<Range<usize>> {
        let mut ranges = Vec::new();

        if self.secondary.is_some() {
            ranges.push(0..self.label.len());
            ranges.push(self.label.len()..full_text.len());
        }

        if let Some(matched) = &self.highlights_text {
            let matched_str = matched.as_str();
            if !matched_str.is_empty() {
                let search_lower = matched_str.to_lowercase();
                let (full_text_lower, offsets) = lowercase_with_offsets(full_text);

                if matched.is_prefix() {
                    // For prefix matching, only check if the text starts with the search term
                    if full_text_lower.starts_with(&search_lower) {
                        ranges.push(0..offsets[search_lower.len() - 1].end);
                    }
                } else {
                    // For full matching, find all occurrences
                    let mut search_start = 0;
                    while let Some(pos) = full_text_lower[search_start..].find(&search_lower) {
                        let match_start = search_start + pos;
                        let match_end = match_start + search_lower.len();

                        ranges.push(offsets[match_start].start..offsets[match_end - 1].end);

                        search_start = match_start + 1;
                        while search_start < full_text_lower.len()
                            && !full_text_lower.is_char_boundary(search_start)
                        {
                            search_start += 1;
                        }

                        if search_start >= full_text_lower.len() {
                            break;
                        }
                    }
                }
            }
        }

        ranges
    }

    fn measure_highlights(
        &self,
        text: &str,
        cx: &mut App,
    ) -> Option<Vec<(Range<usize>, HighlightStyle)>> {
        if self.masked {
            return None;
        }

        let ranges = self.highlight_ranges(text);
        if ranges.is_empty() {
            return None;
        }

        let mut highlights = Vec::new();
        let mut highlight_ranges_added = 0;

        if self.secondary.is_some() {
            highlights.push((ranges[0].clone(), HighlightStyle::default()));
            highlights.push((
                ranges[1].clone(),
                HighlightStyle {
                    color: Some(cx.theme().muted_foreground),
                    ..Default::default()
                },
            ));
            highlight_ranges_added = 2;
        }

        for range in ranges.iter().skip(highlight_ranges_added) {
            highlights.push((
                range.clone(),
                HighlightStyle {
                    color: Some(cx.theme().blue),
                    ..Default::default()
                },
            ));
        }

        Some(gpui::combine_highlights(vec![], highlights).collect())
    }
}

impl Styled for Label {
    fn style(&mut self) -> &mut gpui::StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Label {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let mut text = self.full_text();

        if self.masked {
            text = SharedString::from(MASKED.repeat(text.chars().count()))
        };

        let highlights = self.measure_highlights(&text, cx);
        // Plain text is not in the accessibility tree, so the label carries
        // it. A masked label keeps its text out of the tree.
        let accessible_text = (!self.masked && !text.is_empty()).then(|| text.clone());

        div()
            .id(self.id)
            .test_support()
            .when_some(accessible_text, |this, text| {
                // A `Label` node is named by its value, not its label.
                this.role(gpui::Role::Label).aria_value(text)
            })
            .line_height(rems(1.25))
            .text_color(cx.theme().foreground)
            // Start-aligned in RTL; LTR keeps the inherited alignment.
            .when(LayoutDirection::global(cx).is_rtl(), |this| {
                this.text_start(cx)
            })
            .refine_style(&self.style)
            .child(
                StyledText::new(&text).when_some(highlights, |this, hl| this.with_highlights(hl)),
            )
            .test_text(text)
    }
}

/// `text` with every occurrence of the search `query` drawn in the theme's
/// `list_highlight_foreground` color, matched the way searchable lists filter:
/// by case-insensitive substring.
pub(crate) fn highlight_matches(text: SharedString, query: &str, cx: &App) -> StyledText {
    let style = HighlightStyle {
        color: Some(cx.theme().list_highlight_foreground),
        ..Default::default()
    };
    let highlights = match_ranges(&text, query)
        .into_iter()
        .map(|range| (range, style))
        .collect::<Vec<_>>();

    StyledText::new(text).with_highlights(highlights)
}

/// `text` lowercased, with the byte range in `text` of the character behind
/// every byte of the lowercase form.
///
/// Lowercasing is not byte-for-byte: `İ` becomes two characters and `ẞ` a
/// shorter one. Mapping the lowercased offsets back keeps a match range on
/// character boundaries.
fn lowercase_with_offsets(text: &str) -> (String, Vec<Range<usize>>) {
    let lower = text.to_lowercase();
    let mut offsets = Vec::with_capacity(lower.len());
    for (start, ch) in text.char_indices() {
        let range = start..start + ch.len_utf8();
        for lower_ch in ch.to_lowercase() {
            for _ in 0..lower_ch.len_utf8() {
                offsets.push(range.clone());
            }
        }
    }
    debug_assert_eq!(offsets.len(), lower.len());
    (lower, offsets)
}

/// The byte ranges of `text` covering each case-insensitive occurrence of
/// `query`, at whole characters and without overlaps.
fn match_ranges(text: &str, query: &str) -> Vec<Range<usize>> {
    let query = query.to_lowercase();
    let mut ranges = Vec::new();
    if query.is_empty() {
        return ranges;
    }

    let (lower, offsets) = lowercase_with_offsets(text);
    let mut search_start = 0;
    while let Some(pos) = lower[search_start..].find(&query) {
        let start = search_start + pos;
        let end = start + query.len();
        ranges.push(offsets[start].start..offsets[end - 1].end);

        // A match can end inside a character whose lowercase expands, so skip
        // the rest of that character and keep the ranges apart.
        search_start = end.max(start + 1);
        while search_start < lower.len() && offsets[search_start] == offsets[search_start - 1] {
            search_start += 1;
        }
    }

    ranges
}
