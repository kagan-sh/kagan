//! Compatibility facade for rich text now owned by `gpui-base`.

mod compat;
mod frontmatter;
mod style;

pub use crate::base::text::{
    CaretAffinity, InlineElement, InlineRenderContext, MarkdownBlockParserFn,
    MarkdownBlockRenderFn, MarkdownExtensions, MarkdownNode, MarkdownParseContext, MarkdownPlugin,
    RangeHighlight, RangeHighlightError, RenderedText, SelectionFormat, SourceHit, TableData,
    TaskToggleEvent, TextViewMotion, TextViewState, markdown_ast,
};
pub use compat::{
    Text, TextView, TextViewLayoutState, TextViewPlugin, TextViewPrepaintState, html, markdown,
};
pub use frontmatter::FrontmatterPlugin;
pub use style::TextViewStyle;

use gpui::Styled as _;

#[cfg(test)]
mod window_selection;

/// Derives the Base rich-text style installed by the component theme adapter.
pub(crate) fn base_text_view_style(theme: &crate::component::Theme) -> crate::base::TextViewStyle {
    let radius = theme.semantic_tokens().radius.md;
    let mut table = gpui::StyleRefinement::default();
    table.corner_radii.top_left = Some(radius.into());
    table.corner_radii.top_right = Some(radius.into());
    table.corner_radii.bottom_left = Some(radius.into());
    table.corner_radii.bottom_right = Some(radius.into());
    let mut code_block = gpui::StyleRefinement::default();
    code_block.corner_radii = table.corner_radii.clone();
    let table_head = gpui::StyleRefinement::default()
        .bg(theme.table_head)
        .text_color(theme.table_head_foreground);

    crate::base::TextViewStyle::default()
        .with_foreground(theme.foreground)
        .with_muted_foreground(theme.muted_foreground)
        .with_link(theme.link)
        .with_link_hover(theme.link_hover)
        .with_selection(theme.selection)
        .with_code_background(theme.muted)
        .with_border(theme.border)
        .with_code_block(code_block)
        .with_table(table)
        .with_table_head(table_head)
        .with_table_row_hover(theme.table_hover)
        .with_inline_code(gpui::HighlightStyle {
            background_color: Some(theme.accent),
            ..Default::default()
        })
        .with_dark(theme.is_dark())
}

pub(crate) fn install_text_view_defaults(theme: &crate::component::Theme, cx: &mut gpui::App) {
    // Component's Root sets the theme foreground, so every container that
    // sets its own text color is one a text view should follow.
    let defaults = crate::base::TextViewDefaults::new()
        .with_style(base_text_view_style(theme))
        .with_inherit_text_color(true);

    defaults.install(cx);
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use gpui::{StyleRefinement, Styled as _, px};

    use crate::component::Theme;

    #[test]
    fn component_theme_adapter_maps_text_colors_without_highlighting() {
        let theme = Theme::default();
        let style = super::base_text_view_style(&theme);

        assert_eq!(style.foreground(), theme.foreground);
        assert_eq!(style.muted_foreground(), theme.muted_foreground);
        assert_eq!(style.link(), theme.link);
        assert_eq!(style.selection(), theme.selection);
        assert_eq!(style.inline_code().background_color, Some(theme.accent));
        assert_eq!(style.table_row_hover(), Some(theme.table_hover));
        let radius = theme.semantic_tokens().radius.md;
        assert_eq!(style.table().corner_radii.top_left, Some(radius.into()));
        assert_eq!(style.table().corner_radii.top_right, Some(radius.into()));
        assert_eq!(style.table().corner_radii.bottom_left, Some(radius.into()));
        assert_eq!(style.table().corner_radii.bottom_right, Some(radius.into()));
    }

    #[test]
    fn component_text_view_table_respects_square_base_radius_token() {
        let mut theme = Theme::default();
        theme.radius = gpui::px(0.);

        let style = super::base_text_view_style(&theme);
        let square = Some(gpui::px(0.).into());
        assert_eq!(style.table().corner_radii.top_left, square);
        assert_eq!(style.table().corner_radii.top_right, square);
        assert_eq!(style.table().corner_radii.bottom_left, square);
        assert_eq!(style.table().corner_radii.bottom_right, square);
    }

    #[test]
    fn test_text_view_builder() {
        let mut style = super::TextViewStyle::default();
        style.highlight_theme = crate::component::highlighter::HighlightTheme::default_dark();

        let _: super::TextView = super::markdown("# compatible")
            .style(style)
            .selectable(true)
            .scrollable(true)
            .image_source(|uri| gpui::ImageSource::from(std::path::PathBuf::from(uri.as_ref())))
            .on_task_toggle(|_event, _, _| {});
    }

    #[test]
    fn legacy_text_view_keeps_element_associated_types() {
        fn assert_element_types<T>()
        where
            T: gpui::Element<
                    RequestLayoutState = super::TextViewLayoutState,
                    PrepaintState = super::TextViewPrepaintState,
                >,
        {
        }

        assert_element_types::<super::TextView>();
    }

    #[test]
    fn legacy_default_style_keeps_active_component_theme_colors() {
        let mut theme = Theme::default();
        theme.foreground = gpui::rgb(0xf4f4f5).into();
        theme.link = gpui::rgb(0x38bdf8).into();
        theme.selection = gpui::rgba(0x2563eb66).into();

        let style = super::compat::resolve_component_style(&theme, super::TextViewStyle::default());

        assert_eq!(style.foreground(), theme.foreground);
        assert_eq!(style.link(), theme.link);
        assert_eq!(style.selection(), theme.selection);
    }

    #[test]
    fn legacy_table_refinement_keeps_component_radius() {
        let theme = Theme::default();
        let mut table = gpui::StyleRefinement::default();
        table.overflow.x = Some(gpui::Overflow::Scroll);

        let style = super::compat::resolve_component_style(
            &theme,
            super::TextViewStyle::default().table(table),
        );

        let radius = Some(theme.semantic_tokens().radius.md.into());
        assert_eq!(style.table().corner_radii.top_left, radius);
        assert_eq!(style.table().corner_radii.top_right, radius);
        assert_eq!(style.table().corner_radii.bottom_left, radius);
        assert_eq!(style.table().corner_radii.bottom_right, radius);
        assert_eq!(style.table().overflow.x, Some(gpui::Overflow::Scroll));
    }

    #[test]
    fn legacy_partial_styles_refine_component_theme_defaults() {
        let theme = Theme::default();
        let mut table_head = gpui::StyleRefinement::default();
        table_head.text.font_weight = Some(gpui::FontWeight::BOLD);
        let inline_code = gpui::HighlightStyle {
            font_style: Some(gpui::FontStyle::Italic),
            ..Default::default()
        };

        let style = super::compat::resolve_component_style(
            &theme,
            super::TextViewStyle::default()
                .table_head(table_head)
                .inline_code(inline_code),
        );

        assert_eq!(style.table_head().background, Some(theme.table_head.into()));
        assert_eq!(
            style.table_head().text.color,
            Some(theme.table_head_foreground)
        );
        assert_eq!(
            style.table_head().text.font_weight,
            Some(gpui::FontWeight::BOLD)
        );
        assert_eq!(style.inline_code().background_color, Some(theme.accent));
        assert_eq!(
            style.inline_code().font_style,
            Some(gpui::FontStyle::Italic)
        );
    }

    #[test]
    fn legacy_heading_configuration_maps_to_base_heading_refinements() {
        let theme = Theme::default();
        let mut legacy = super::TextViewStyle::default();
        legacy.heading_base_font_size = px(10.);
        legacy.heading_font_size = Some(Arc::new(|level, base| base * level as f32));

        let style = super::compat::resolve_component_style(&theme, legacy);

        assert_eq!(
            style.heading(2),
            StyleRefinement::default().text_size(px(20.))
        );
    }
}
