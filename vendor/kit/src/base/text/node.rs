use std::{
    borrow::Cow,
    collections::HashMap,
    ops::Range,
    sync::{Arc, Mutex},
};

use gpui::{
    AnyElement, App, Axis, Bounds, DefiniteLength, Div, Element, ElementId, FontStyle, FontWeight,
    GlobalElementId, HighlightStyle, Hsla, Image, ImageFormat, ImageSource, InspectorElementId,
    InteractiveElement as _, IntoElement, IsZero as _, LayoutId, ObjectFit, Overflow,
    ParentElement, Pixels, Point, Refineable as _, Rems, ScrollHandle, SharedString, SharedUri,
    StatefulInteractiveElement, StyleRefinement, Styled, StyledImage as _, TextAlign,
    TextStyleRefinement, WhiteSpace, Window, div, img, prelude::FluentBuilder as _, px, relative,
    rems,
};
use markdown::mdast;

use crate::base::{
    GlobalState, ScrollableMask, Scrollbar, StyledExt, h_flex,
    scrollable_mask::horizontal_scroll_area,
    text::{
        CodeBlockActionsFn, CodeBlockHighlighterFn, Link, LinkClickHandlerFn, LinkFn,
        MarkdownExtensions, MarkdownNode, TableActionsFn, TaskToggleEvent, TaskToggleHandlerFn,
        document::{NodeRenderOptions, PrevBlock, flow_position},
        inline::{
            Inline, InlineHighlight, InlineState, code_insets, combine_highlights,
            point_in_text_selection, text_runs, text_size_ranges,
        },
        inline_flow::{BrokenImage, InlineFlow, InlineFlowItem, slice_ranges},
        text_view::linked_image,
    },
    theme::ActiveTheme as _,
};

use super::{
    SelectionFormat, TextViewStyle,
    utils::{list_item_prefix, ordered_list_ordinal},
};

const CHECK_SVG_LIGHT: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none"><path d="m3.25 8.25 3 3 6.5-7" stroke="white" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/></svg>"#;
const CHECK_SVG_DARK: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none"><path d="m3.25 8.25 3 3 6.5-7" stroke="black" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/></svg>"#;

#[derive(Clone, Copy, Debug, Eq, PartialEq, PartialOrd, Ord)]
pub(crate) struct TextLeafKey {
    block_start: usize,
    ordinal: usize,
}

impl From<TextLeafKey> for ElementId {
    fn from(key: TextLeafKey) -> Self {
        let mut bytes = [0; 20];
        bytes[..8].copy_from_slice(&(key.block_start as u64).to_le_bytes());
        bytes[8..16].copy_from_slice(&(key.ordinal as u64).to_le_bytes());
        ElementId::OpaqueId(bytes)
    }
}

impl TextLeafKey {
    pub(crate) fn block(start: usize) -> Self {
        Self {
            block_start: start,
            ordinal: 0,
        }
    }

    pub(crate) fn table_cell(table_start: usize, ordinal: usize) -> Self {
        Self {
            block_start: table_start,
            ordinal: ordinal + 1,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum BlockNode {
    Root {
        children: Vec<BlockNode>,
        align: Option<TextAlign>,
        indent: bool,
        span: Option<Span>,
    },
    Paragraph(Paragraph),
    Heading {
        level: u8,
        children: Paragraph,
        span: Option<Span>,
    },
    Blockquote {
        children: Vec<BlockNode>,
        span: Option<Span>,
    },
    Surface {
        name: SharedString,
        children: Vec<BlockNode>,
        span: Option<Span>,
    },
    List {
        children: Vec<BlockNode>,
        ordered: bool,
        start: Option<u32>,
        span: Option<Span>,
    },
    ListItem {
        children: Vec<BlockNode>,
        spread: bool,
        checked: Option<bool>,
        task_marker: Option<Span>,
        span: Option<Span>,
    },
    CodeBlock(CodeBlock),
    Custom {
        node: MarkdownNode,
        state: BlockState,
    },
    Table(Table),
    Break {
        span: Option<Span>,
    },
    HorizontalRule {
        span: Option<Span>,
    },
    Definition {
        identifier: SharedString,
        url: SharedString,
        title: Option<SharedString>,
        span: Option<Span>,
    },
    Unknown,
}

#[derive(Debug, Clone, Default)]
pub struct BlockState {
    selection: Arc<Mutex<Option<BlockSelection>>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BlockSelection {
    Empty,
    Full,
}

impl BlockState {
    fn selection(&self) -> Option<BlockSelection> {
        self.selection.lock().ok().and_then(|selection| *selection)
    }

    fn set_selection(&self, value: Option<BlockSelection>) {
        if let Ok(mut selection) = self.selection.lock() {
            *selection = value;
        }
    }

    fn is_selected(&self) -> bool {
        self.selection() == Some(BlockSelection::Full)
    }

    fn has_selection_observation(&self) -> bool {
        self.selection().is_some()
    }

    fn clear_selection(&self) {
        self.set_selection(None);
    }
}

impl PartialEq for BlockState {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

pub(super) struct CustomBlockSelectionProjection {
    state: BlockState,
    bounds: Bounds<Pixels>,
}

impl CustomBlockSelectionProjection {
    pub(super) fn project(&self, start: Point<Pixels>, end: Point<Pixels>) {
        self.state
            .set_selection(custom_block_selection(self.bounds, start, end));
    }

    pub(super) fn deselect(&self) {
        self.state.set_selection(None);
    }
}

fn custom_block_selection(
    bounds: Bounds<Pixels>,
    start: Point<Pixels>,
    end: Point<Pixels>,
) -> Option<BlockSelection> {
    if bounds.size.width <= Pixels::ZERO
        || bounds.size.height <= Pixels::ZERO
        || bounds.bottom() <= start.y.min(end.y)
        || bounds.top() > start.y.max(end.y)
    {
        return None;
    }
    Some(if custom_block_is_selected(bounds, start, end) {
        BlockSelection::Full
    } else {
        BlockSelection::Empty
    })
}

struct TableCellElement(AnyElement);

impl Element for TableCellElement {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.0.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(view) = GlobalState::global(cx).text_view_state() {
            view.read(cx)
                .selection_adapter
                .record_table_cell(bounds, cx);
        }
        GlobalState::global(cx).push_table_cell(bounds);
        self.0.prepaint(window, cx);
        GlobalState::global(cx).pop_table_cell();
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        GlobalState::global(cx).push_table_cell(bounds);
        self.0.paint(window, cx);
        GlobalState::global(cx).pop_table_cell();
    }
}

struct CustomBlockElement {
    content: AnyElement,
    state: BlockState,
}

impl Element for CustomBlockElement {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.content.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.content.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let view = GlobalState::global(cx).text_view_state();
        let selection = view.as_ref().and_then(|view| {
            let state = view.read(cx);
            if !state.is_selectable() {
                return None;
            }
            if state.is_all_selected() {
                return Some(BlockSelection::Full);
            }
            if state.preserve_inline_selection {
                return self.state.selection();
            }
            let (start, end) = state.painted_selection_points(cx)?;
            custom_block_selection(bounds, start, end)
        });
        self.state.set_selection(selection);
        if let Some(view) = &view {
            if view.read(cx).is_selectable() {
                view.read(cx).selection_adapter.register_copy_projection(
                    super::selection_adapter::CopyProjection::CustomBlock(
                        CustomBlockSelectionProjection {
                            state: self.state.clone(),
                            bounds,
                        },
                    ),
                    cx,
                );
            }
            let visible = bounds.intersect(&window.content_mask().bounds);
            if view.read(cx).is_selectable()
                && visible.size.width > Pixels::ZERO
                && visible.size.height > Pixels::ZERO
            {
                view.read(cx)
                    .selection_adapter
                    .register_inline(vec![visible]);
            }
        }
        self.content.paint(window, cx);
        if selection == Some(BlockSelection::Full) {
            let color = view.as_ref().unwrap().read(cx).text_view_style.selection();
            window.paint_quad(gpui::fill(bounds, color));
        }
    }
}

fn custom_block_is_selected(
    bounds: Bounds<Pixels>,
    start: Point<Pixels>,
    end: Point<Pixels>,
) -> bool {
    let (start_inside, end_inside) = (bounds.contains(&start), bounds.contains(&end));
    start != end
        && !(start_inside && end_inside)
        && (start_inside
            || end_inside
            || point_in_text_selection(
                bounds.origin,
                bounds.size.width,
                start,
                end,
                bounds.size.height,
            ))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SelectionStyles {
    None,
    One,
    Mixed,
}

impl SelectionStyles {
    fn merge(&mut self, other: Self) {
        *self = match (*self, other) {
            (Self::None, other) | (other, Self::None) => other,
            _ => Self::Mixed,
        };
    }
}

#[derive(Clone, Copy)]
enum BlockTextKind {
    All,
    Selected,
    SelectedSource,
}

impl BlockNode {
    pub(super) fn is_list_item(&self) -> bool {
        matches!(self, Self::ListItem { .. })
    }

    fn draws_nothing(&self) -> bool {
        match self {
            Self::Definition { .. } | Self::Break { .. } | Self::Unknown => true,
            Self::Root { children, .. } => children.iter().all(Self::draws_nothing),
            Self::Paragraph(paragraph) => paragraph
                .children()
                .iter()
                .all(|inline| inline.as_image().is_none() && inline.text().trim().is_empty()),
            _ => false,
        }
    }

    pub fn span(&self) -> Option<Span> {
        match self {
            BlockNode::Root { span, .. } => *span,
            BlockNode::Paragraph(paragraph) => paragraph.span,
            BlockNode::Heading { span, .. } => *span,
            BlockNode::Blockquote { span, .. } => *span,
            BlockNode::Surface { span, .. } => *span,
            BlockNode::List { span, .. } => *span,
            BlockNode::ListItem { span, .. } => *span,
            BlockNode::CodeBlock(code_block) => code_block.span,
            BlockNode::Custom { node, .. } => node.span,
            BlockNode::Table(table) => table.span,
            BlockNode::Break { span, .. } => *span,
            BlockNode::HorizontalRule { span, .. } => *span,
            BlockNode::Definition { span, .. } => *span,
            BlockNode::Unknown { .. } => None,
        }
    }

    pub(super) fn text(&self) -> String {
        self.text_by_kind(BlockTextKind::All)
    }

    pub(super) fn selected_text(&self, format: SelectionFormat) -> String {
        self.text_by_kind(match format {
            SelectionFormat::Plain => BlockTextKind::Selected,
            SelectionFormat::Source | SelectionFormat::SourceAcrossStyles => {
                BlockTextKind::SelectedSource
            }
        })
    }

    pub(super) fn selection_styles(&self) -> SelectionStyles {
        let mut styles = SelectionStyles::None;
        match self {
            BlockNode::Root { children, .. }
            | BlockNode::Blockquote { children, .. }
            | BlockNode::Surface { children, .. }
            | BlockNode::List { children, .. }
            | BlockNode::ListItem { children, .. } => {
                for child in children {
                    styles.merge(child.selection_styles());
                }
            }
            BlockNode::Paragraph(paragraph) => styles = paragraph.selection_styles(),
            BlockNode::Heading { children, .. } => styles = children.selection_styles(),
            BlockNode::Table(table) => {
                for row in &table.children {
                    for cell in &row.children {
                        styles.merge(cell.children.selection_styles());
                    }
                }
            }
            BlockNode::CodeBlock(code_block) => {
                if code_block.has_selection() {
                    styles = SelectionStyles::One;
                }
            }
            BlockNode::Custom { state, .. } => {
                if state.is_selected() {
                    styles = SelectionStyles::Mixed;
                }
            }
            BlockNode::Definition { .. }
            | BlockNode::Break { .. }
            | BlockNode::HorizontalRule { .. }
            | BlockNode::Unknown => {}
        }
        styles
    }

    pub(super) fn selected_source_range(&self) -> SourceRangeSelection {
        let mut selected = SourceRangeSelection::Unselected;
        match self {
            BlockNode::Root { children, .. }
            | BlockNode::Blockquote { children, .. }
            | BlockNode::Surface { children, .. }
            | BlockNode::List { children, .. }
            | BlockNode::ListItem { children, .. } => {
                for child in children {
                    selected.merge(child.selected_source_range());
                }
            }
            BlockNode::Paragraph(paragraph) => selected = paragraph.selected_source_range(),
            BlockNode::Heading { children, .. } => selected = children.selected_source_range(),
            BlockNode::Table(table) => {
                for row in &table.children {
                    for cell in &row.children {
                        selected.merge(cell.children.selected_source_range());
                    }
                }
            }
            BlockNode::CodeBlock(code_block) => selected = code_block.selected_source_range(),
            BlockNode::Custom { node, state } => {
                if state.is_selected() {
                    selected = node
                        .source_range()
                        .map_or(SourceRangeSelection::Unmapped, SourceRangeSelection::Mapped);
                }
            }
            BlockNode::Definition { .. }
            | BlockNode::Break { .. }
            | BlockNode::HorizontalRule { .. }
            | BlockNode::Unknown => {}
        }
        selected
    }

    fn text_by_kind(&self, kind: BlockTextKind) -> String {
        let mut text = String::new();
        match self {
            BlockNode::Root { children, .. } => {
                let block_text = Self::children_text(children, kind);
                if !block_text.is_empty() {
                    text.push_str(&block_text);
                    text.push('\n');
                }
            }
            BlockNode::Paragraph(paragraph) => {
                let block_text = match kind {
                    BlockTextKind::All => paragraph.text(),
                    BlockTextKind::Selected => paragraph.selected_text(),
                    BlockTextKind::SelectedSource => paragraph.selected_source(),
                };
                if !block_text.is_empty() {
                    text.push_str(&block_text);
                    text.push('\n');
                }
            }
            BlockNode::Heading {
                level, children, ..
            } => {
                let block_text = match kind {
                    BlockTextKind::All => children.text(),
                    BlockTextKind::Selected => children.selected_text(),
                    BlockTextKind::SelectedSource => children.selected_source(),
                };
                if !block_text.is_empty() {
                    if matches!(kind, BlockTextKind::SelectedSource) {
                        text.push_str(&"#".repeat(*level as usize));
                        text.push(' ');
                    }
                    text.push_str(&block_text);
                    text.push('\n');
                }
            }
            BlockNode::List {
                children,
                ordered,
                start,
                ..
            } => {
                if matches!(kind, BlockTextKind::SelectedSource) {
                    text.push_str(&list_selected_source(children, *ordered, *start, ""));
                } else {
                    text.push_str(&Self::children_text(children, kind));
                }
            }
            BlockNode::ListItem { children, .. } => {
                text.push_str(&Self::children_text(children, kind));
            }
            BlockNode::Blockquote { children, .. } => {
                let block_text = Self::children_text(children, kind);

                if !block_text.is_empty() {
                    if matches!(kind, BlockTextKind::SelectedSource) {
                        text.push_str(&quoted_source(None, &block_text));
                    } else {
                        text.push_str(&block_text);
                    }
                    text.push('\n');
                }
            }
            BlockNode::Surface { name, children, .. } => {
                let block_text = Self::children_text(children, kind);
                if matches!(kind, BlockTextKind::SelectedSource) {
                    if !block_text.is_empty() {
                        text.push_str(&quoted_source(Some(name), &block_text));
                        text.push('\n');
                    }
                } else {
                    text.push_str(&block_text);
                }
            }
            BlockNode::Table(table) => {
                if matches!(kind, BlockTextKind::SelectedSource) {
                    let block_text = table_selected_source(table);
                    if !block_text.is_empty() {
                        text.push_str(&block_text);
                        text.push('\n');
                    }
                } else {
                    let mut block_text = String::new();
                    for row in table.children.iter() {
                        let mut row_texts = vec![];
                        for cell in row.children.iter() {
                            match kind {
                                BlockTextKind::All => row_texts.push(cell.children.text()),
                                _ => {
                                    let selected = cell.children.selected_text();
                                    if !selected.is_empty() {
                                        row_texts.push(selected);
                                    }
                                }
                            }
                        }
                        if !row_texts.is_empty() {
                            block_text.push_str(&row_texts.join(" "));
                            block_text.push('\n');
                        }
                    }

                    if !block_text.is_empty() {
                        text.push_str(&block_text);
                        text.push('\n');
                    }
                }
            }
            BlockNode::CodeBlock(code_block) => {
                let block_text = match kind {
                    BlockTextKind::All => code_block.text(),
                    BlockTextKind::Selected => code_block.selected_text(),
                    BlockTextKind::SelectedSource => code_block.selected_source(),
                };
                if !block_text.is_empty() {
                    text.push_str(&block_text);
                    text.push('\n');
                }
            }
            BlockNode::Custom { node, state } => {
                if matches!(kind, BlockTextKind::All) || state.is_selected() {
                    let content = match kind {
                        BlockTextKind::SelectedSource => Cow::Owned(node.to_markdown()),
                        _ => Cow::Borrowed(node.as_text()),
                    };
                    if !content.is_empty() {
                        text.push_str(&content);
                        text.push('\n');
                    }
                }
            }
            BlockNode::Definition { .. }
            | BlockNode::Break { .. }
            | BlockNode::HorizontalRule { .. }
            | BlockNode::Unknown { .. } => {}
        }

        text
    }

    fn children_text(children: &[BlockNode], kind: BlockTextKind) -> String {
        let mut text = String::new();
        for child in children.iter() {
            text.push_str(&child.text_by_kind(kind));
        }

        text
    }

    pub(super) fn has_selection(&self) -> bool {
        match self {
            BlockNode::Root { children, .. }
            | BlockNode::Blockquote { children, .. }
            | BlockNode::Surface { children, .. }
            | BlockNode::List { children, .. }
            | BlockNode::ListItem { children, .. } => {
                children.iter().any(|child| child.has_selection())
            }
            BlockNode::Paragraph(paragraph) => paragraph.has_selection(),
            BlockNode::Heading { children, .. } => children.has_selection(),
            BlockNode::Table(table) => table.children.iter().any(|row| {
                row.children
                    .iter()
                    .any(|cell| cell.children.has_selection())
            }),
            BlockNode::CodeBlock(code_block) => code_block.has_selection(),
            BlockNode::Custom { state, .. } => state.has_selection_observation(),
            BlockNode::Definition { .. }
            | BlockNode::Break { .. }
            | BlockNode::HorizontalRule { .. }
            | BlockNode::Unknown { .. } => false,
        }
    }

    pub(super) fn clear_selection(&self) {
        match self {
            BlockNode::Root { children, .. }
            | BlockNode::Blockquote { children, .. }
            | BlockNode::Surface { children, .. }
            | BlockNode::List { children, .. }
            | BlockNode::ListItem { children, .. } => {
                for child in children.iter() {
                    child.clear_selection();
                }
            }
            BlockNode::Paragraph(paragraph) => paragraph.clear_selection(),
            BlockNode::Heading { children, .. } => children.clear_selection(),
            BlockNode::Table(table) => {
                for row in table.children.iter() {
                    for cell in row.children.iter() {
                        cell.children.clear_selection();
                    }
                }
            }
            BlockNode::CodeBlock(code_block) => code_block.clear_selection(),
            BlockNode::Custom { state, .. } => {
                state.clear_selection();
            }
            BlockNode::Definition { .. }
            | BlockNode::Break { .. }
            | BlockNode::HorizontalRule { .. }
            | BlockNode::Unknown { .. } => {}
        }
    }

    pub(super) fn detached_states(&self) -> Self {
        match self {
            Self::Root {
                children,
                align,
                indent,
                span,
            } => Self::Root {
                children: children.iter().map(Self::detached_states).collect(),
                align: *align,
                indent: *indent,
                span: *span,
            },
            Self::Paragraph(paragraph) => Self::Paragraph(paragraph.detached_states()),
            Self::Heading {
                level,
                children,
                span,
            } => Self::Heading {
                level: *level,
                children: children.detached_states(),
                span: *span,
            },
            Self::Blockquote { children, span } => Self::Blockquote {
                children: children.iter().map(Self::detached_states).collect(),
                span: *span,
            },
            Self::Surface {
                name,
                children,
                span,
            } => Self::Surface {
                name: name.clone(),
                children: children.iter().map(Self::detached_states).collect(),
                span: *span,
            },
            Self::List {
                children,
                ordered,
                start,
                span,
            } => Self::List {
                children: children.iter().map(Self::detached_states).collect(),
                ordered: *ordered,
                start: *start,
                span: *span,
            },
            Self::ListItem {
                children,
                spread,
                checked,
                task_marker,
                span,
            } => Self::ListItem {
                children: children.iter().map(Self::detached_states).collect(),
                spread: *spread,
                checked: *checked,
                task_marker: *task_marker,
                span: *span,
            },
            Self::CodeBlock(code_block) => Self::CodeBlock(code_block.detached_states()),
            Self::Custom { node, .. } => Self::Custom {
                node: node.clone(),
                state: BlockState::default(),
            },
            Self::Table(table) => Self::Table(table.detached_states()),
            Self::Break { span } => Self::Break { span: *span },
            Self::HorizontalRule { span } => Self::HorizontalRule { span: *span },
            Self::Definition {
                identifier,
                url,
                title,
                span,
            } => Self::Definition {
                identifier: identifier.clone(),
                url: url.clone(),
                title: title.clone(),
                span: *span,
            },
            Self::Unknown => Self::Unknown,
        }
    }
}

#[allow(unused)]
#[derive(Debug, Default, Clone, PartialEq)]
pub struct LinkMark {
    pub url: SharedString,
    pub identifier: Option<SharedString>,
    pub title: Option<SharedString>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextScript {
    Super,
    Sub,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct TextMark {
    pub bold: bool,
    pub italic: bool,
    pub strikethrough: bool,
    pub underline: bool,
    pub code: bool,
    pub highlight: Option<Hsla>,
    pub link: Option<LinkMark>,
    pub script: Option<TextScript>,
}

impl TextMark {
    pub fn bold(mut self) -> Self {
        self.bold = true;
        self
    }

    pub fn italic(mut self) -> Self {
        self.italic = true;
        self
    }

    pub fn strikethrough(mut self) -> Self {
        self.strikethrough = true;
        self
    }

    pub fn underline(mut self) -> Self {
        self.underline = true;
        self
    }

    pub fn code(mut self) -> Self {
        self.code = true;
        self
    }

    pub fn highlight(mut self, color: Hsla) -> Self {
        self.highlight = Some(color);
        self
    }

    pub fn link(mut self, link: impl Into<LinkMark>) -> Self {
        self.link = Some(link.into());
        self
    }

    pub fn superscript(mut self) -> Self {
        self.script = Some(TextScript::Super);
        self
    }

    pub fn subscript(mut self) -> Self {
        self.script = Some(TextScript::Sub);
        self
    }

    pub fn merge(&mut self, other: TextMark) {
        self.bold |= other.bold;
        self.italic |= other.italic;
        self.strikethrough |= other.strikethrough;
        self.underline |= other.underline;
        self.code |= other.code;
        if other.highlight.is_some() {
            self.highlight = other.highlight;
        }
        if let Some(link) = other.link {
            self.link = Some(link);
        }
        if self.script.is_none() {
            self.script = other.script;
        }
    }
}

#[derive(Debug, Default, Copy, Clone, PartialEq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

#[derive(Debug, Default, Copy, Clone, PartialEq, Eq)]
pub enum VerticalAlign {
    #[default]
    Baseline,
}

#[allow(unused)]
#[derive(Default, Clone)]
pub struct ImageNode {
    pub url: SharedUri,
    pub link: Option<LinkMark>,
    pub title: Option<SharedString>,
    pub alt: Option<SharedString>,
    pub width: Option<DefiniteLength>,
    pub height: Option<DefiniteLength>,
    pub vertical_align: VerticalAlign,
    pub(crate) span: Option<Span>,
}

impl ImageNode {
    pub fn title(&self) -> String {
        self.title
            .clone()
            .unwrap_or_else(|| self.alt.clone().unwrap_or_default())
            .to_string()
    }

    pub(super) fn source(&self) -> ImageSource {
        self.url.clone().into()
    }
}

impl std::fmt::Debug for ImageNode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ImageNode")
            .field("url", &self.url)
            .field("link", &self.link)
            .field("title", &self.title)
            .field("alt", &self.alt)
            .field("width", &self.width)
            .field("height", &self.height)
            .field("vertical_align", &self.vertical_align)
            .field("span", &self.span)
            .finish()
    }
}

impl PartialEq for ImageNode {
    fn eq(&self, other: &Self) -> bool {
        self.url == other.url
            && self.link == other.link
            && self.title == other.title
            && self.alt == other.alt
            && self.width == other.width
            && self.height == other.height
            && self.vertical_align == other.vertical_align
            && self.span == other.span
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SourceSegment {
    pub(crate) rendered: Range<usize>,
    pub(crate) source: Range<usize>,
    pub(crate) linear: bool,
}

pub(crate) enum SourceRangeSelection {
    Unselected,
    Mapped(Range<usize>),
    Unmapped,
}

impl SourceRangeSelection {
    pub(crate) fn merge(&mut self, other: Self) {
        match (&mut *self, other) {
            (_, Self::Unselected) => {}
            (_, Self::Unmapped) => *self = Self::Unmapped,
            (Self::Unselected, mapped @ Self::Mapped(_)) => *self = mapped,
            (Self::Mapped(selected), Self::Mapped(range)) => {
                selected.start = selected.start.min(range.start);
                selected.end = selected.end.max(range.end);
            }
            (Self::Unmapped, Self::Mapped(_)) => {}
        }
    }

    pub(crate) fn into_range(self) -> Option<Range<usize>> {
        match self {
            Self::Mapped(range) => Some(range),
            Self::Unselected | Self::Unmapped => None,
        }
    }
}

fn source_range_for_segments(
    segments: &[SourceSegment],
    selection: Range<usize>,
) -> Option<Range<usize>> {
    fn mapped_source_start(segment: &SourceSegment, rendered_start: usize) -> usize {
        if segment.linear {
            segment.source.start + rendered_start.saturating_sub(segment.rendered.start)
        } else {
            segment.source.start
        }
    }

    fn mapped_source_end(segment: &SourceSegment, rendered_end: usize) -> usize {
        if segment.linear {
            segment.source.start
                + rendered_end
                    .min(segment.rendered.end)
                    .saturating_sub(segment.rendered.start)
        } else {
            segment.source.end
        }
    }

    if selection.start >= selection.end {
        return None;
    }

    let mut overlapping = segments.iter().filter(|segment| {
        segment.rendered.start < selection.end && segment.rendered.end > selection.start
    });
    let first = overlapping.next()?;
    if first.rendered.start > selection.start {
        return None;
    }
    let mut rendered_end = first.rendered.end;
    let source_start = mapped_source_start(first, selection.start);
    let mut source_end = mapped_source_end(first, selection.end);
    for segment in overlapping {
        if segment.rendered.start > rendered_end {
            return None;
        }
        rendered_end = rendered_end.max(segment.rendered.end);
        source_end = mapped_source_end(segment, selection.end);
    }
    (rendered_end >= selection.end).then_some(source_start..source_end)
}

#[derive(Default, Clone, Debug)]
pub struct InlineNode {
    pub(crate) text: SharedString,
    pub(crate) image: Option<ImageNode>,
    pub(crate) marks: Vec<(Range<usize>, TextMark)>,
    pub(crate) source_segments: Vec<SourceSegment>,
    pub(crate) soft_break_ranges: Vec<Range<usize>>,

    pub(super) state: Arc<Mutex<InlineState>>,
}

impl PartialEq for InlineNode {
    fn eq(&self, other: &Self) -> bool {
        self.text == other.text
            && self.image == other.image
            && self.marks == other.marks
            && self.source_segments == other.source_segments
            && self.soft_break_ranges == other.soft_break_ranges
    }
}

pub(crate) fn wrap_with_mark(text: &str, mark: &TextMark) -> String {
    if text.is_empty() {
        return String::new();
    }

    let mut out = text.to_string();
    if mark.code {
        out = format!("`{}`", out);
    }
    if mark.italic {
        out = format!("*{}*", out);
    }
    if mark.bold {
        out = format!("**{}**", out);
    }
    if mark.strikethrough {
        out = format!("~~{}~~", out);
    }
    if mark.underline {
        out = format!("<u>{}</u>", out);
    }
    if let Some(script) = mark.script {
        out = match script {
            TextScript::Super => format!("<sup>{}</sup>", out),
            TextScript::Sub => format!("<sub>{}</sub>", out),
        };
    }
    if mark.highlight.is_some() {
        out = format!("=={}==", out);
    }
    if let Some(link) = &mark.link {
        out = match &link.title {
            Some(title) => format!("[{}]({} \"{}\")", out, link.url, title),
            None => format!("[{}]({})", out, link.url),
        };
    }
    out
}

#[derive(Default)]
struct MarkdownSource {
    pieces: Vec<(String, Vec<TextMark>)>,
    has_images: bool,
}

impl MarkdownSource {
    fn push_str(&mut self, source: &str) {
        self.push_marked(source, &TextMark::default());
    }

    fn push_marked(&mut self, source: &str, mark: &TextMark) {
        if source.is_empty() {
            return;
        }
        let mut layers = Vec::new();
        if let Some(link) = &mark.link {
            layers.push(TextMark {
                link: Some(link.clone()),
                ..Default::default()
            });
        }
        if let Some(highlight) = mark.highlight {
            layers.push(TextMark {
                highlight: Some(highlight),
                ..Default::default()
            });
        }
        if mark.underline {
            layers.push(TextMark::default().underline());
        }
        if let Some(script) = mark.script {
            layers.push(TextMark {
                script: Some(script),
                ..Default::default()
            });
        }
        if mark.strikethrough {
            layers.push(TextMark::default().strikethrough());
        }
        if mark.bold {
            layers.push(TextMark::default().bold());
        }
        if mark.italic {
            layers.push(TextMark::default().italic());
        }
        if mark.code {
            layers.push(TextMark::default().code());
        }
        self.pieces.push((source.to_string(), layers));
    }

    fn push_text(
        &mut self,
        text: &str,
        marks: &[(Range<usize>, TextMark)],
        selection: Range<usize>,
    ) {
        let start = selection.start.min(text.len());
        let end = selection.end.min(text.len());
        if start >= end {
            return;
        }
        let mut boundaries = vec![start, end];
        for (range, _) in marks {
            let lo = range.start.max(start);
            let hi = range.end.min(end);
            if lo < hi {
                boundaries.push(lo);
                boundaries.push(hi);
            }
        }
        boundaries.sort_unstable();
        boundaries.dedup();

        let mut cursor = start;
        for part in boundaries.windows(2) {
            let (lo, hi) = (part[0], part[1]);
            if cursor < lo {
                self.push_str(&text[cursor..lo]);
            }
            let mut mark = TextMark::default();
            let mut marked = false;
            for (range, candidate) in marks {
                if range.start <= lo && hi <= range.end {
                    mark.merge(candidate.clone());
                    marked = true;
                }
            }
            if marked {
                self.push_marked(&text[lo..hi], &mark);
            } else {
                self.push_str(&text[lo..hi]);
            }
            cursor = hi;
        }
        debug_assert_eq!(cursor, end);
    }

    fn push_images(&mut self, images: &[String]) {
        if images.is_empty() {
            return;
        }
        self.has_images = true;
        self.push_str(&images.join(""));
    }

    fn is_empty(&self) -> bool {
        self.pieces.is_empty()
    }

    fn styles(&self) -> SelectionStyles {
        if self.is_empty() {
            SelectionStyles::None
        } else if !self.has_images && self.pieces.windows(2).all(|pair| pair[0].1 == pair[1].1) {
            SelectionStyles::One
        } else {
            SelectionStyles::Mixed
        }
    }

    fn finish(mut self) -> String {
        fn write(pieces: &mut [(String, Vec<TextMark>)]) -> String {
            let mut out = String::new();
            let mut offset = 0;
            while offset < pieces.len() {
                let Some((mark, count)) = pieces[offset]
                    .1
                    .iter()
                    .map(|mark| {
                        let count = pieces[offset..]
                            .iter()
                            .take_while(|(_, layers)| layers.contains(mark))
                            .count();
                        (mark.clone(), count)
                    })
                    .reduce(|best, candidate| {
                        if candidate.1 > best.1 {
                            candidate
                        } else {
                            best
                        }
                    })
                else {
                    out.push_str(&pieces[offset].0);
                    offset += 1;
                    continue;
                };
                let group = &mut pieces[offset..offset + count];
                for (_, layers) in group.iter_mut() {
                    layers.retain(|layer| layer != &mark);
                }
                let content = write(group);
                out.push_str(&wrap_with_mark(&content, &mark));
                offset += count;
            }
            out
        }
        write(&mut self.pieces)
    }
}

#[derive(Default)]
struct RunSelection {
    emitted: bool,
    at_start: bool,
    at_end: bool,
}

fn emit_run(
    state: &Arc<Mutex<InlineState>>,
    run: &[(usize, &InlineNode)],
    pending_images: &mut Vec<String>,
    out: &mut MarkdownSource,
) -> RunSelection {
    let mut selected = RunSelection::default();
    let Ok(state) = state.lock() else {
        return selected;
    };
    let Some(selection) = &state.selection else {
        return selected;
    };
    if selection.start >= selection.end {
        return selected;
    }

    selected.at_start = selection.start == 0;
    selected.at_end = selection.end >= state.text.len();

    for (start, child) in run {
        let end = start + child.text.len();
        let lo = selection.start.max(*start);
        let hi = selection.end.min(end);
        if lo >= hi {
            continue;
        }

        if !selected.emitted {
            if selected.at_start {
                out.push_images(pending_images);
            }
            pending_images.clear();
        }
        selected.emitted = true;

        out.push_text(&child.text, &child.marks, (lo - start)..(hi - start));
    }

    selected
}

fn image_markdown(image: &ImageNode) -> String {
    let alt = image.alt.clone().unwrap_or_default();
    let title = image
        .title
        .clone()
        .map_or(String::new(), |title| format!(" \"{}\"", title));
    format!("![{}]({}{})", alt, image.url, title)
}

fn table_selected_source(table: &Table) -> String {
    let cell_source = |cell: &TableCell| cell.children.selected_source().replace('\n', " ");

    let mut selected = table
        .children
        .iter()
        .flat_map(|row| row.children.iter())
        .map(cell_source)
        .filter(|source| !source.trim().is_empty());
    match (selected.next(), selected.next()) {
        (None, _) => return String::new(),
        (Some(only), None) => return only.trim().to_string(),
        _ => {}
    }

    let mut lines: Vec<String> = Vec::new();
    for (row_ix, row) in table.children.iter().enumerate() {
        let cells: Vec<String> = row
            .children
            .iter()
            .map(|cell| cell_source(cell).trim().to_string())
            .collect();
        lines.push(format!("| {} |", cells.join(" | ")));

        if row_ix == 0 {
            let aligns: Vec<String> = (0..row.children.len())
                .map(|ix| {
                    match table.column_align(ix) {
                        ColumnumnAlign::None | ColumnumnAlign::Left => ":--",
                        ColumnumnAlign::Center => ":-:",
                        ColumnumnAlign::Right => "--:",
                    }
                    .to_string()
                })
                .collect();
            lines.push(format!("| {} |", aligns.join(" | ")));
        }
    }

    lines.join("\n")
}

fn quoted_source(marker: Option<&SharedString>, text: &str) -> String {
    marker
        .map(|name| format!("[!{name}]"))
        .into_iter()
        .chain(text.trim_end_matches('\n').lines().map(str::to_string))
        .map(|line| {
            if line.is_empty() {
                ">".to_string()
            } else {
                format!("> {line}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn list_selected_source(
    children: &[BlockNode],
    ordered: bool,
    start: Option<u32>,
    indent: &str,
) -> String {
    let mut out = String::new();
    let mut item_ix = 0usize;

    for child in children {
        let BlockNode::ListItem {
            children: item_children,
            checked,
            ..
        } = child
        else {
            continue;
        };

        let marker = if ordered {
            format!("{}. ", ordered_list_ordinal(start, item_ix))
        } else {
            "- ".to_string()
        };
        let checkbox = match checked {
            Some(true) => "[x] ",
            Some(false) => "[ ] ",
            None => "",
        };
        let child_indent = format!("{}{}", indent, " ".repeat(marker.len()));

        let mut content = String::new();
        let mut nested = String::new();
        for sub in item_children {
            if let BlockNode::List {
                children: sub_children,
                ordered: sub_ordered,
                start: sub_start,
                ..
            } = sub
            {
                nested.push_str(&list_selected_source(
                    sub_children,
                    *sub_ordered,
                    *sub_start,
                    &child_indent,
                ));
            } else {
                content.push_str(&sub.text_by_kind(BlockTextKind::SelectedSource));
            }
        }
        let content = content.trim_end_matches('\n');

        if content.is_empty() && nested.is_empty() {
            item_ix += 1;
            continue;
        }

        if content.is_empty() {
            out.push_str(indent);
            out.push_str(&marker);
            out.push_str(checkbox.trim_end());
            out.push('\n');
        } else {
            let mut lines = content.lines();
            if let Some(first) = lines.next() {
                out.push_str(indent);
                out.push_str(&marker);
                out.push_str(checkbox);
                out.push_str(first);
                out.push('\n');
            }
            for line in lines {
                out.push_str(&child_indent);
                out.push_str(line);
                out.push('\n');
            }
        }
        out.push_str(&nested);
        item_ix += 1;
    }

    out
}

impl InlineNode {
    pub fn new(text: impl Into<SharedString>) -> Self {
        Self {
            text: text.into(),
            image: None,
            marks: vec![],
            source_segments: vec![],
            soft_break_ranges: vec![],
            state: Arc::new(Mutex::new(InlineState::default())),
        }
    }

    pub fn image(image: ImageNode) -> Self {
        let mut this = Self::new("");
        this.image = Some(image);
        this
    }

    fn detached_states(&self) -> Self {
        Self {
            text: self.text.clone(),
            image: self.image.clone(),
            marks: self.marks.clone(),
            source_segments: self.source_segments.clone(),
            soft_break_ranges: self.soft_break_ranges.clone(),
            state: Arc::new(Mutex::new(InlineState::default())),
        }
    }

    pub fn marks(mut self, marks: Vec<(Range<usize>, TextMark)>) -> Self {
        self.marks = marks;
        self
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn as_image(&self) -> Option<&ImageNode> {
        self.image.as_ref()
    }

    pub(crate) fn source_segments(mut self, source_segments: Vec<SourceSegment>) -> Self {
        self.source_segments = source_segments;
        self
    }

    fn selected_source_range(&self, selection: Range<usize>) -> Option<Range<usize>> {
        source_range_for_segments(&self.source_segments, selection)
    }
}

#[derive(Debug, Clone, Default)]
pub struct Paragraph {
    pub(super) span: Option<Span>,
    pub(super) children: Vec<InlineNode>,
    pub(super) link_refs: HashMap<SharedString, SharedString>,

    pub(crate) state: Arc<Mutex<InlineState>>,
    pub(super) render_cache: ParagraphRenderCache,
}

#[derive(Default)]
pub(super) struct ParagraphRenderCache {
    plain: Mutex<Option<Arc<ParagraphRender>>>,
    flow: Mutex<Option<Arc<FlowRender>>>,
}

impl Clone for ParagraphRenderCache {
    fn clone(&self) -> Self {
        Self {
            plain: Mutex::new(self.plain.lock().ok().and_then(|cache| cache.clone())),
            flow: Mutex::new(self.flow.lock().ok().and_then(|cache| cache.clone())),
        }
    }
}

impl std::fmt::Debug for ParagraphRenderCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ParagraphRenderCache")
    }
}

struct ParagraphRender {
    style: RenderStyle,
    text: SharedString,
    highlights: Vec<(Range<usize>, InlineHighlight)>,
    links: Vec<(Range<usize>, LinkMark)>,
    replaced: Vec<Option<LinkMark>>,
}

impl ParagraphRender {
    fn drawn_links(&self) -> Vec<(Range<usize>, LinkMark)> {
        self.links
            .iter()
            .zip(&self.replaced)
            .filter_map(|((range, _), link)| Some((range.clone(), link.clone()?)))
            .collect()
    }
}

struct FlowRender {
    style: RenderStyle,
    texts: Vec<FlowText>,
    links: Vec<(LinkMark, Option<LinkMark>)>,
}

impl FlowRender {
    fn is_current(&self, node_cx: &NodeContext, cx: &App) -> bool {
        self.style.is_current(node_cx, cx)
            && self
                .links
                .iter()
                .all(|(link, replaced)| node_cx.link(link, cx) == *replaced)
    }
}

#[derive(Default)]
struct FlowText {
    end: Option<usize>,
    text: SharedString,
    highlights: Arc<[(Range<usize>, InlineHighlight)]>,
    links: Arc<[(Range<usize>, LinkMark)]>,
}

struct RenderStyle {
    style: Arc<TextViewStyle>,
    mono_font: SharedString,
    background: Hsla,
}

impl RenderStyle {
    fn new(node_cx: &NodeContext, cx: &App) -> Self {
        let theme = cx.theme();
        Self {
            style: node_cx.style.clone(),
            mono_font: theme.tokens.typography.mono,
            background: theme.tokens.colors.background,
        }
    }

    fn is_current(&self, node_cx: &NodeContext, cx: &App) -> bool {
        let theme = cx.theme();
        (Arc::ptr_eq(&self.style, &node_cx.style) || *self.style == *node_cx.style)
            && self.mono_font == theme.tokens.typography.mono
            && self.background == theme.tokens.colors.background
    }
}

impl PartialEq for Paragraph {
    fn eq(&self, other: &Self) -> bool {
        self.span == other.span
            && self.children == other.children
            && self.link_refs == other.link_refs
    }
}

impl Paragraph {
    pub(crate) fn new(text: String) -> Self {
        Self {
            span: None,
            children: vec![InlineNode::new(&text)],
            link_refs: HashMap::new(),
            state: Arc::new(Mutex::new(InlineState::default())),
            render_cache: ParagraphRenderCache::default(),
        }
    }

    fn plain_render(
        &self,
        node_cx: &NodeContext,
        cx: &App,
    ) -> (
        SharedString,
        Vec<(Range<usize>, InlineHighlight)>,
        Vec<(Range<usize>, LinkMark)>,
    ) {
        if let Ok(cache) = self.render_cache.plain.lock()
            && let Some(cached) = cache.as_ref()
            && cached.style.is_current(node_cx, cx)
            && cached
                .links
                .iter()
                .zip(&cached.replaced)
                .all(|((_, link), replaced)| node_cx.link(link, cx) == *replaced)
        {
            return (
                cached.text.clone(),
                cached.highlights.clone(),
                cached.drawn_links(),
            );
        }

        let mut text = String::new();
        let mut highlights: Vec<(Range<usize>, InlineHighlight)> = vec![];
        let mut links: Vec<(Range<usize>, LinkMark)> = vec![];
        let mut replaced = vec![];
        let mut offset = 0;
        for inline_node in &self.children {
            let text_len = inline_node.text.len();
            text.push_str(&inline_node.text);
            let mut node_highlights = vec![];
            for (range, style) in &inline_node.marks {
                let inner_range = (offset + range.start)..(offset + range.end);
                let mut highlight = mark_highlight(style, node_cx, cx);
                if let Some(link_mark) = style.link.clone() {
                    let link = node_cx.link(&link_mark, cx);
                    if link.is_some() {
                        highlight.style.color = Some(node_cx.style.link());
                        highlight.style.underline = Some(link_underline(&node_cx.style));
                    }
                    links.push((inner_range.clone(), link_mark));
                    replaced.push(link);
                }
                node_highlights.push((inner_range, highlight));
            }
            append_node_highlights(&mut highlights, node_highlights);
            offset += text_len;
        }
        let text = SharedString::from(text);
        let render = Arc::new(ParagraphRender {
            style: RenderStyle::new(node_cx, cx),
            text: text.clone(),
            highlights: highlights.clone(),
            links,
            replaced,
        });
        let links = render.drawn_links();
        if let Ok(mut cache) = self.render_cache.plain.lock() {
            *cache = Some(render);
        }
        (text, highlights, links)
    }

    pub(super) fn selected_text(&self) -> String {
        let mut text = String::new();

        for c in self.children.iter() {
            let Ok(state) = c.state.lock() else {
                continue;
            };
            if let Some(selection) = &state.selection {
                text.push_str(&state.text[selection.start..selection.end]);
            }
        }

        if let Ok(state) = self.state.lock()
            && let Some(selection) = &state.selection
        {
            text.push_str(&state.text[selection.start..selection.end]);
        }

        text
    }

    pub(super) fn selected_source_range(&self) -> SourceRangeSelection {
        let mut selected = SourceRangeSelection::Unselected;
        let mut run: Vec<(usize, &InlineNode)> = Vec::new();
        let mut offset = 0;
        let mut pending_images: Vec<Option<Span>> = Vec::new();
        let mut enters_image = true;

        let include_run = |state: &Arc<Mutex<InlineState>>,
                           run: &[(usize, &InlineNode)]|
         -> (SourceRangeSelection, RunSelection) {
            let Ok(state) = state.lock() else {
                return (SourceRangeSelection::Unmapped, RunSelection::default());
            };
            let Some(selection) = state.selection else {
                return (SourceRangeSelection::Unselected, RunSelection::default());
            };
            if selection.start >= selection.end {
                return (SourceRangeSelection::Unselected, RunSelection::default());
            }

            let mut run_selection = RunSelection {
                at_start: selection.start == 0,
                at_end: selection.end >= state.text.len(),
                ..Default::default()
            };
            let mut mapped = SourceRangeSelection::Unselected;
            let mut rendered_end = selection.start;
            for (start, child) in run {
                let end = start + child.text.len();
                let lo = selection.start.max(*start);
                let hi = selection.end.min(end);
                if lo >= hi {
                    continue;
                }
                run_selection.emitted = true;
                if lo > rendered_end {
                    return (SourceRangeSelection::Unmapped, run_selection);
                }
                let Some(range) = child.selected_source_range((lo - start)..(hi - start)) else {
                    return (SourceRangeSelection::Unmapped, run_selection);
                };
                mapped.merge(SourceRangeSelection::Mapped(range));
                rendered_end = rendered_end.max(hi);
            }
            if rendered_end < selection.end {
                (SourceRangeSelection::Unmapped, run_selection)
            } else {
                (mapped, run_selection)
            }
        };

        let merge_images = |selected: &mut SourceRangeSelection, images: &mut Vec<Option<Span>>| {
            for span in images.drain(..) {
                selected.merge(
                    span.map(|span| SourceRangeSelection::Mapped(span.start..span.end))
                        .unwrap_or(SourceRangeSelection::Unmapped),
                );
            }
        };

        for child in &self.children {
            if let Some(image) = &child.image {
                let run_before = !run.is_empty();
                let (run_range, run_selection) = include_run(&child.state, &run);
                if run_selection.emitted && run_selection.at_start {
                    merge_images(&mut selected, &mut pending_images);
                }
                selected.merge(run_range);
                if run_before {
                    enters_image = run_selection.emitted && run_selection.at_end;
                }
                if enters_image {
                    pending_images.push(image.span);
                } else {
                    pending_images.clear();
                }
                run.clear();
                offset = 0;
                continue;
            }
            run.push((offset, child));
            offset += child.text.len();
        }

        let (trailing_range, trailing) = include_run(&self.state, &run);
        if trailing.emitted && trailing.at_start {
            merge_images(&mut selected, &mut pending_images);
        }
        selected.merge(trailing_range);
        if !trailing.emitted
            && enters_image
            && !matches!(selected, SourceRangeSelection::Unselected)
        {
            merge_images(&mut selected, &mut pending_images);
        }
        selected
    }

    pub(super) fn selected_source(&self) -> String {
        self.selected_markdown().finish()
    }

    pub(super) fn selection_styles(&self) -> SelectionStyles {
        self.selected_markdown().styles()
    }

    fn selected_markdown(&self) -> MarkdownSource {
        let mut source = MarkdownSource::default();
        let mut pending_images: Vec<String> = Vec::new();
        let mut run: Vec<(usize, &InlineNode)> = Vec::new();
        let mut offset = 0;
        let mut enters_image = true;

        for child in self.children.iter() {
            let Some(image) = &child.image else {
                run.push((offset, child));
                offset += child.text.len();
                continue;
            };

            let run_before = !run.is_empty();
            let selected = emit_run(&child.state, &run, &mut pending_images, &mut source);
            if run_before {
                enters_image = selected.emitted && selected.at_end;
            }
            if enters_image {
                pending_images.push(image_markdown(image));
            } else {
                pending_images.clear();
            }

            run.clear();
            offset = 0;
        }

        let trailing = emit_run(&self.state, &run, &mut pending_images, &mut source);
        if !trailing.emitted && enters_image && !source.is_empty() {
            source.push_images(&pending_images);
        }

        source
    }

    pub(super) fn text(&self) -> String {
        let mut text = String::new();
        for node in self.children.iter() {
            text.push_str(&node.text);
        }
        text
    }

    pub(super) fn has_selection(&self) -> bool {
        self.children
            .iter()
            .any(|c| c.state.lock().is_ok_and(|state| state.selection.is_some()))
            || self
                .state
                .lock()
                .is_ok_and(|state| state.selection.is_some())
    }

    pub(super) fn clear_selection(&self) {
        for c in self.children.iter() {
            if let Ok(mut state) = c.state.lock() {
                state.selection = None;
            }
        }

        if let Ok(mut state) = self.state.lock() {
            state.selection = None;
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Table {
    pub(crate) children: Vec<TableRow>,
    pub(crate) column_aligns: Vec<ColumnumnAlign>,
    pub(crate) span: Option<Span>,
    pub(crate) table_data_cache: TableDataCache,
    pub(crate) column_widths_cache: TableColumnWidthsCache,
}

#[derive(Default)]
pub(crate) struct TableDataCache(Mutex<Option<Arc<TableData>>>);

impl Clone for TableDataCache {
    fn clone(&self) -> Self {
        let cached = self.0.lock().ok().and_then(|cache| cache.clone());
        Self(Mutex::new(cached))
    }
}

impl PartialEq for TableDataCache {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl std::fmt::Debug for TableDataCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TableDataCache")
    }
}

#[derive(Default)]
pub(crate) struct TableColumnWidthsCache(Mutex<Option<Arc<TableColumnWidths>>>);

impl Clone for TableColumnWidthsCache {
    fn clone(&self) -> Self {
        let cached = self.0.lock().ok().and_then(|cache| cache.clone());
        Self(Mutex::new(cached))
    }
}

impl PartialEq for TableColumnWidthsCache {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl std::fmt::Debug for TableColumnWidthsCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TableColumnWidthsCache")
    }
}

fn text_system_id(window: &Window) -> usize {
    std::rc::Rc::as_ptr(window.text_system()) as usize
}

struct TableColumnWidths {
    text_system: usize,
    text_styles: TableTextStyles,
    rem_size: Pixels,
    mono_family: SharedString,
    inline_code: HighlightStyle,
    widths: Vec<f32>,
    custom_cells: Vec<(usize, usize)>,
}

#[derive(Clone, PartialEq)]
struct TableTextStyles {
    head: gpui::TextStyle,
    body: gpui::TextStyle,
    head_refinement: TextStyleRefinement,
    body_refinement: TextStyleRefinement,
}

impl TableTextStyles {
    fn new(style: &TextViewStyle, window: &Window) -> Self {
        let mut body_refinement = style.table().text.clone();
        let mut head_refinement = body_refinement.clone();
        head_refinement.refine(&style.table_head().text);
        head_refinement.refine(&style.table_cell().text);
        body_refinement.refine(&style.table_cell().text);
        let mut head = window.text_style();
        let mut body = head.clone();
        head.refine(&head_refinement);
        body.refine(&body_refinement);
        Self {
            head,
            body,
            head_refinement,
            body_refinement,
        }
    }

    fn row(&self, row_ix: usize) -> &gpui::TextStyle {
        if row_ix == 0 { &self.head } else { &self.body }
    }

    fn row_refinement(&self, row_ix: usize) -> &TextStyleRefinement {
        if row_ix == 0 {
            &self.head_refinement
        } else {
            &self.body_refinement
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct TableData {
    pub headers: Vec<String>,
    pub rows: Vec<Vec<String>>,
    pub markdown: String,
    pub span: Option<Range<usize>>,
}

impl Table {
    fn detached_states(&self) -> Self {
        Self {
            children: self
                .children
                .iter()
                .map(|row| TableRow {
                    children: row
                        .children
                        .iter()
                        .map(|cell| TableCell {
                            children: cell.children.detached_states(),
                            width: cell.width,
                        })
                        .collect(),
                })
                .collect(),
            column_aligns: self.column_aligns.clone(),
            span: self.span,
            table_data_cache: self.table_data_cache.clone(),
            column_widths_cache: self.column_widths_cache.clone(),
        }
    }

    pub(crate) fn column_align(&self, index: usize) -> ColumnumnAlign {
        self.column_aligns.get(index).copied().unwrap_or_default()
    }

    pub(crate) fn to_markdown(&self) -> String {
        let mut lines: Vec<String> = Vec::with_capacity(self.children.len() + 1);

        for (row_ix, row) in self.children.iter().enumerate() {
            let cells: Vec<String> = row
                .children
                .iter()
                .map(|cell| {
                    cell.children
                        .to_markdown()
                        .trim()
                        .replace('\n', " ")
                        .replace('|', "\\|")
                })
                .collect();
            lines.push(format!("| {} |", cells.join(" | ")));

            if row_ix == 0 {
                let aligns: Vec<String> = (0..row.children.len())
                    .map(|ix| {
                        match self.column_align(ix) {
                            ColumnumnAlign::None | ColumnumnAlign::Left => ":--",
                            ColumnumnAlign::Center => ":-:",
                            ColumnumnAlign::Right => "--:",
                        }
                        .to_string()
                    })
                    .collect();
                lines.push(format!("| {} |", aligns.join(" | ")));
            }
        }

        lines.join("\n")
    }

    pub(crate) fn table_data(&self) -> TableData {
        let row_text = |row: &TableRow| {
            row.children
                .iter()
                .map(|cell| cell.children.text().trim().to_string())
                .collect::<Vec<_>>()
        };

        TableData {
            headers: self.children.first().map(row_text).unwrap_or_default(),
            rows: self.children.iter().skip(1).map(row_text).collect(),
            markdown: self.to_markdown(),
            span: self.span.map(|span| span.start..span.end),
        }
    }

    fn cached_table_data(&self) -> Arc<TableData> {
        if let Ok(cache) = self.table_data_cache.0.lock()
            && let Some(cached) = cache.as_ref()
        {
            return cached.clone();
        }

        let data = Arc::new(self.table_data());
        if let Ok(mut cache) = self.table_data_cache.0.lock() {
            *cache = Some(data.clone());
        }
        data
    }
}

#[derive(Debug, Default, Copy, Clone, PartialEq)]
pub enum ColumnumnAlign {
    #[default]
    None,
    Left,
    Center,
    Right,
}

impl From<mdast::AlignKind> for ColumnumnAlign {
    fn from(value: mdast::AlignKind) -> Self {
        match value {
            mdast::AlignKind::None => ColumnumnAlign::None,
            mdast::AlignKind::Left => ColumnumnAlign::Left,
            mdast::AlignKind::Center => ColumnumnAlign::Center,
            mdast::AlignKind::Right => ColumnumnAlign::Right,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct TableRow {
    pub children: Vec<TableCell>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct TableCell {
    pub children: Paragraph,
    pub width: Option<DefiniteLength>,
}

impl Paragraph {
    pub(crate) fn set_span(&mut self, span: Span) {
        self.span = Some(span);
    }

    pub fn push(&mut self, text: InlineNode) {
        self.children.push(text);
        self.invalidate_render_cache();
    }

    pub fn children(&self) -> &[InlineNode] {
        &self.children
    }

    fn detached_states(&self) -> Self {
        Self {
            span: self.span,
            children: self
                .children
                .iter()
                .map(InlineNode::detached_states)
                .collect(),
            link_refs: self.link_refs.clone(),
            state: Arc::new(Mutex::new(InlineState::default())),
            render_cache: self.render_cache.clone(),
        }
    }

    pub(crate) fn push_image(&mut self, image: ImageNode) {
        self.children.push(InlineNode::image(image));
        self.invalidate_render_cache();
    }

    fn invalidate_render_cache(&mut self) {
        self.render_cache = ParagraphRenderCache::default();
    }
}

#[derive(Debug, Clone)]
pub struct CodeBlock {
    lang: Option<SharedString>,
    meta: Option<SharedString>,
    state: Arc<Mutex<InlineState>>,
    highlight_cache: Arc<Mutex<Option<CachedCodeBlockHighlights>>>,
    pub(crate) source_segments: Vec<SourceSegment>,
    pub span: Option<Span>,
}

struct CachedCodeBlockHighlights {
    highlighter: Arc<CodeBlockHighlighterFn>,
    styles: Vec<(Range<usize>, HighlightStyle)>,
}

impl std::fmt::Debug for CachedCodeBlockHighlights {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CachedCodeBlockHighlights")
            .field("styles", &self.styles)
            .finish_non_exhaustive()
    }
}

impl PartialEq for CodeBlock {
    fn eq(&self, other: &Self) -> bool {
        self.lang == other.lang
            && self.meta == other.meta
            && self.code() == other.code()
            && self.span == other.span
    }
}

impl CodeBlock {
    pub fn lang(&self) -> Option<SharedString> {
        self.lang.clone()
    }

    pub fn meta(&self) -> Option<SharedString> {
        self.meta.clone()
    }

    pub fn with_meta(mut self, meta: Option<SharedString>) -> Self {
        self.meta = meta;
        self
    }

    pub fn code(&self) -> SharedString {
        self.state
            .lock()
            .map(|state| state.text.clone())
            .unwrap_or_default()
    }

    pub fn from_code(code: impl Into<SharedString>, lang: Option<impl Into<SharedString>>) -> Self {
        Self::new(code.into(), lang.map(Into::into), None::<Span>)
    }

    pub fn new(
        code: SharedString,
        lang: Option<SharedString>,
        span: Option<impl Into<Span>>,
    ) -> Self {
        let state = Arc::new(Mutex::new(InlineState::default()));
        if let Ok(mut state) = state.lock() {
            state.set_text(code);
        }

        Self {
            lang,
            meta: None,
            state,
            highlight_cache: Arc::new(Mutex::new(None)),
            source_segments: vec![],
            span: span.map(|s| s.into()),
        }
    }

    pub(crate) fn source_segments(mut self, source_segments: Vec<SourceSegment>) -> Self {
        self.source_segments = source_segments;
        self
    }

    fn detached_states(&self) -> Self {
        let mut state = InlineState::default();
        state.set_text(self.code());
        Self {
            lang: self.lang.clone(),
            meta: self.meta.clone(),
            state: Arc::new(Mutex::new(state)),
            highlight_cache: Arc::new(Mutex::new(None)),
            source_segments: self.source_segments.clone(),
            span: self.span,
        }
    }

    pub(super) fn selected_source_range(&self) -> SourceRangeSelection {
        let Ok(state) = self.state.lock() else {
            return SourceRangeSelection::Unmapped;
        };
        let Some(selection) = state.selection else {
            return SourceRangeSelection::Unselected;
        };
        if selection.start >= selection.end {
            return SourceRangeSelection::Unselected;
        }
        source_range_for_segments(&self.source_segments, selection.start..selection.end)
            .map(SourceRangeSelection::Mapped)
            .unwrap_or(SourceRangeSelection::Unmapped)
    }

    fn highlighted_styles(
        &self,
        highlighter: &Arc<CodeBlockHighlighterFn>,
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        if let Ok(cache) = self.highlight_cache.lock()
            && let Some(cache) = cache.as_ref()
            && Arc::ptr_eq(&cache.highlighter, highlighter)
        {
            return cache.styles.clone();
        }

        let code_len = self.code().len();
        let styles = highlighter(self)
            .into_iter()
            .filter(|(range, _)| range.start <= range.end && range.end <= code_len)
            .collect::<Vec<_>>();
        if let Ok(mut cache) = self.highlight_cache.lock() {
            *cache = Some(CachedCodeBlockHighlights {
                highlighter: highlighter.clone(),
                styles: styles.clone(),
            });
        }
        styles
    }

    pub(super) fn selected_text(&self) -> String {
        let mut text = String::new();
        if let Ok(state) = self.state.lock()
            && let Some(selection) = &state.selection
        {
            text.push_str(&state.text[selection.start..selection.end]);
        }
        text
    }

    pub(super) fn selected_source(&self) -> String {
        let code = self.selected_text();
        if code.is_empty() {
            return String::new();
        }
        let lang = self.lang.clone().unwrap_or_default();
        let code = code.trim_end_matches('\n');
        format!("```{}\n{}\n```", lang, code)
    }

    pub(super) fn text(&self) -> String {
        self.state
            .lock()
            .map(|state| state.text.to_string())
            .unwrap_or_default()
    }

    pub(super) fn has_selection(&self) -> bool {
        self.state
            .lock()
            .is_ok_and(|state| state.selection.is_some())
    }

    pub(super) fn clear_selection(&self) {
        if let Ok(mut state) = self.state.lock() {
            state.selection = None;
        }
    }

    fn render(
        &self,
        options: &NodeRenderOptions,
        node_cx: &NodeContext,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let style = &node_cx.style;
        let lang_label = self
            .lang()
            .filter(|lang| !lang.is_empty() && node_cx.code_block_actions.is_none())
            .map(|lang| {
                div()
                    .absolute()
                    .top(px(7.))
                    .right_3()
                    .font_family(cx.theme().tokens.typography.sans)
                    .text_size(cx.theme().tokens.typography.xs.size)
                    .line_height(px(16.))
                    .text_color(style.muted_foreground())
                    .child(lang)
            });

        let block = div()
            .w_full()
            .min_w_0()
            .px_4()
            .pt(if lang_label.is_some() {
                px(28.)
            } else {
                px(14.)
            })
            .pb(px(14.))
            .bg(style.code_background())
            .border_1()
            .border_color(style.border())
            .font_family(cx.theme().tokens.typography.mono)
            .text_size(cx.theme().tokens.typography.mono_md.size)
            .line_height(relative(1.6))
            .relative()
            .refine_style(&style.code_block())
            .child(Inline::new(
                self.state.clone(),
                vec![],
                node_cx
                    .code_block_highlighter
                    .as_ref()
                    .map(|highlighter| self.highlighted_styles(highlighter))
                    .unwrap_or_default()
                    .into_iter()
                    .map(|(range, style)| (range, InlineHighlight::from(style)))
                    .collect(),
                node_cx.link_click_handler.clone(),
            ));
        let actions = node_cx.code_block_actions.clone().map(|actions| {
            div()
                .id("actions")
                .absolute()
                .top_2()
                .right_2()
                .bg(style.code_background())
                .rounded(cx.theme().tokens.radius.md)
                .child(actions(&self, window, cx))
        });
        let id = block_element_id("codeblock", self.span, options.ix);
        let block = if matches!(style.code_block().overflow.y, Some(Overflow::Scroll)) {
            let scroll_handle = window
                .use_keyed_state(
                    block_element_id("codeblock-scroll", self.span, options.ix),
                    cx,
                    |_, _| ScrollHandle::default(),
                )
                .read(cx)
                .clone();
            div()
                .id(id.clone())
                .w_full()
                .min_w_0()
                .relative()
                .child(block.id("scroll").track_scroll(&scroll_handle))
                .child(ScrollableMask::new(Axis::Vertical, &scroll_handle).id(id))
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .child(Scrollbar::vertical(&scroll_handle)),
                )
                .children(actions)
                .children(lang_label)
                .into_any_element()
        } else {
            match actions {
                Some(actions) => block.id(id).child(actions).into_any_element(),
                None => block.children(lang_label).into_any_element(),
            }
        };

        gapped(
            block,
            if options.is_last {
                rems(0.)
            } else {
                style.paragraph_gap()
            },
        )
    }
}

#[derive(Default, Clone)]
pub(crate) struct NodeContext {
    pub(crate) offset: usize,
    pub(crate) link_refs: HashMap<SharedString, LinkMark>,
    pub(crate) footnotes: super::format::markdown::Footnotes,
    pub(crate) style: Arc<TextViewStyle>,
    pub(crate) code_block_actions: Option<Arc<CodeBlockActionsFn>>,
    pub(crate) code_block_highlighter: Option<Arc<CodeBlockHighlighterFn>>,
    pub(crate) table_actions: Option<Arc<TableActionsFn>>,
    pub(crate) image_source: Option<Arc<super::text_view::ImageSourceFn>>,
    pub(crate) link_click_handler: Option<Arc<LinkClickHandlerFn>>,
    pub(crate) link_hook: Option<Arc<LinkFn>>,
    pub(crate) task_toggle_handler: Option<Arc<TaskToggleHandlerFn>>,
    pub(crate) markdown_extensions: Arc<MarkdownExtensions>,
    pub(crate) body_font_size: Pixels,
}

impl NodeContext {
    pub(crate) fn link(&self, link: &LinkMark, cx: &App) -> Option<LinkMark> {
        let resolved = link
            .identifier
            .as_ref()
            .and_then(|identifier| self.link_refs.get(identifier))
            .unwrap_or(link);
        let Some(hook) = &self.link_hook else {
            return Some(resolved.clone());
        };
        let replaced = hook(
            &Link {
                url: resolved.url.clone(),
                title: resolved.title.clone(),
            },
            cx,
        )?;
        Some(LinkMark {
            url: replaced.url,
            identifier: None,
            title: replaced.title,
        })
    }

    fn image_source(&self, image: &ImageNode) -> ImageSource {
        match &self.image_source {
            Some(resolve) => resolve(&image.url),
            None => image.source(),
        }
    }

    pub(super) fn add_ref(&mut self, identifier: SharedString, link: LinkMark) {
        self.link_refs.insert(identifier, link);
    }
}

impl PartialEq for NodeContext {
    fn eq(&self, other: &Self) -> bool {
        self.link_refs == other.link_refs && self.style == other.style
    }
}

fn mark_text_color(highlight: Hsla, background: Hsla) -> Hsla {
    fn channel(value: f32) -> f32 {
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    }
    let rgb = background.to_rgb().blend(highlight.to_rgb());
    let luminance = 0.2126 * channel(rgb.r) + 0.7152 * channel(rgb.g) + 0.0722 * channel(rgb.b);
    if (luminance + 0.05) * (luminance + 0.05) > 0.0525 {
        gpui::black()
    } else {
        gpui::white()
    }
}

pub(crate) fn mark_highlight(mark: &TextMark, node_cx: &NodeContext, cx: &App) -> InlineHighlight {
    let mut highlight = HighlightStyle::default();
    if mark.bold {
        highlight.font_weight = Some(FontWeight::BOLD);
    }
    if mark.italic {
        highlight.font_style = Some(FontStyle::Italic);
    }
    if mark.strikethrough {
        highlight.strikethrough = Some(gpui::StrikethroughStyle {
            thickness: gpui::px(1.),
            ..Default::default()
        });
    }
    if mark.underline {
        highlight.underline = Some(gpui::UnderlineStyle {
            thickness: gpui::px(1.),
            ..Default::default()
        });
    }
    let mut font_family = None;
    if mark.code {
        highlight = highlight.highlight(node_cx.style.inline_code_highlight());
        let style = node_cx.style.inline_code_style();
        highlight = highlight.highlight(HighlightStyle {
            color: style.text.color,
            font_weight: style.text.font_weight,
            font_style: style.text.font_style,
            underline: style.text.underline,
            strikethrough: style.text.strikethrough,
            ..Default::default()
        });
        font_family = Some(
            style
                .text
                .font_family
                .clone()
                .unwrap_or_else(|| cx.theme().tokens.typography.mono),
        );
    }
    if let Some(color) = mark.highlight {
        highlight.background_color = Some(color);
        if color.a > 0.0 {
            highlight.color = Some(mark_text_color(color, cx.theme().tokens.colors.background));
        }
    }
    let font_size_scale = match (mark.code, mark.script) {
        (true, Some(_)) => Some(0.875 * 0.75),
        (true, None) => Some(0.875),
        (false, Some(_)) => Some(0.75),
        (false, None) => None,
    };
    let baseline_shift_em = match mark.script {
        Some(TextScript::Super) => Some(0.5),
        Some(TextScript::Sub) => Some(-0.25),
        None => None,
    };
    InlineHighlight {
        style: highlight,
        font_family,
        font_size_scale,
        code_style: mark.code.then(|| node_cx.style.inline_code_style().clone()),
        baseline_shift_em,
    }
}

fn append_node_highlights(
    highlights: &mut Vec<(Range<usize>, InlineHighlight)>,
    node_highlights: Vec<(Range<usize>, InlineHighlight)>,
) {
    if highlights.last().is_some_and(|(last, _)| {
        node_highlights
            .iter()
            .any(|(range, _)| !range.is_empty() && range.start < last.end)
    }) {
        *highlights = combine_highlights(std::mem::take(highlights), node_highlights);
    } else {
        highlights.extend(combine_highlights([], node_highlights));
    }
}

impl Paragraph {
    fn inline_highlights(
        &self,
        node_cx: &NodeContext,
        cx: &App,
    ) -> Vec<(Range<usize>, InlineHighlight)> {
        let mut highlights = vec![];
        let mut offset = 0;
        for inline_node in &self.children {
            let node_highlights = inline_node
                .marks
                .iter()
                .map(|(range, mark)| {
                    (
                        (offset + range.start)..(offset + range.end),
                        mark_highlight(mark, node_cx, cx),
                    )
                })
                .collect::<Vec<_>>();
            append_node_highlights(&mut highlights, node_highlights);
            offset += inline_node.text.len();
        }
        highlights
    }

    fn render(
        &self,
        leaf_key: Option<TextLeafKey>,
        node_cx: &NodeContext,
        _window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let children = &self.children;

        if self.should_render_inline_flow() {
            return InlineFlow::new(
                self.element_id(leaf_key),
                self.inline_flow_items(node_cx, cx),
                node_cx.link_click_handler.clone(),
            )
            .into_any_element();
        }

        let has_image = children.iter().any(|child| child.image.is_some());
        if !has_image {
            let (text, highlights, links) = self.plain_render(node_cx, cx);
            if text.is_empty() {
                return div().into_any_element();
            }
            if let Ok(mut state) = self.state.lock() {
                state.set_text(text);
            }
            return Inline::new(
                self.state.clone(),
                links,
                highlights,
                node_cx.link_click_handler.clone(),
            )
            .into_any_element();
        }

        let mut child_nodes: Vec<AnyElement> = vec![];

        let mut text = String::new();
        let mut highlights: Vec<(Range<usize>, InlineHighlight)> = vec![];
        let mut links: Vec<(Range<usize>, LinkMark)> = vec![];
        let mut offset = 0;

        for (ix, inline_node) in children.iter().enumerate() {
            let text_len = inline_node.text.len();
            text.push_str(&inline_node.text);

            if let Some(image) = &inline_node.image {
                if text.len() > 0 {
                    if let Ok(mut state) = inline_node.state.lock() {
                        state.set_text(text.clone().into());
                    }
                    child_nodes.push(
                        Inline::new(
                            inline_node.state.clone(),
                            links.clone(),
                            highlights.clone(),
                            node_cx.link_click_handler.clone(),
                        )
                        .into_any_element(),
                    );
                }
                let link_click_handler = node_cx.link_click_handler.clone();
                let image_link = image.link.as_ref().and_then(|link| node_cx.link(link, cx));
                let alt = image.alt.clone().unwrap_or_default();
                let element = img(node_cx.image_source(image))
                    .id(ix)
                    .object_fit(ObjectFit::Contain)
                    .max_w(relative(1.))
                    .when_some(image.width, |this, width| this.w(width))
                    .when_some(image.height, |this, height| this.h(height))
                    .with_fallback(move || BrokenImage::new(alt.clone()).into_any_element())
                    .when_some(image_link, |this, link| {
                        linked_image(this, link.url, link_click_handler.clone())
                    })
                    .into_any_element();
                child_nodes.push(element);

                text.clear();
                links.clear();
                highlights.clear();
                offset = 0;
            } else {
                let mut node_highlights = vec![];
                for (range, style) in &inline_node.marks {
                    let inner_range = (offset + range.start)..(offset + range.end);
                    let mut highlight = mark_highlight(style, node_cx, cx);

                    if let Some(link_mark) = style.link.as_ref()
                        && let Some(link) = node_cx.link(link_mark, cx)
                    {
                        highlight.style.color = Some(node_cx.style.link());
                        highlight.style.underline = Some(link_underline(&node_cx.style));
                        links.push((inner_range.clone(), link));
                    }

                    node_highlights.push((inner_range, highlight));
                }

                append_node_highlights(&mut highlights, node_highlights);
                offset += text_len;
            }
        }

        if text.len() > 0 {
            if let Ok(mut state) = self.state.lock() {
                state.set_text(text.into());
            }
            child_nodes.push(
                Inline::new(
                    self.state.clone(),
                    links,
                    highlights,
                    node_cx.link_click_handler.clone(),
                )
                .into_any_element(),
            );
        }

        if !has_image {
            return child_nodes
                .pop()
                .unwrap_or_else(|| div().into_any_element());
        }

        div()
            .id(self.element_id(leaf_key))
            .children(child_nodes)
            .into_any_element()
    }

    fn element_id(&self, leaf_key: Option<TextLeafKey>) -> ElementId {
        match leaf_key {
            Some(key) => ElementId::from(key),
            None => ElementId::NamedInteger(
                "p".into(),
                Arc::as_ptr(&self.state) as *const () as usize as u64,
            ),
        }
    }

    fn should_render_inline_flow(&self) -> bool {
        let images = self
            .children
            .iter()
            .filter(|child| child.image.is_some())
            .count();
        let has_text = self.children.iter().any(|child| !child.text.is_empty());
        images > 1
            || (images > 0 && has_text)
            || self.children.iter().any(|child| {
                child
                    .marks
                    .iter()
                    .any(|(_, mark)| mark.code || mark.script.is_some())
            })
    }

    fn inline_flow_items(&self, node_cx: &NodeContext, cx: &mut App) -> Vec<InlineFlowItem> {
        let render = self.flow_render(node_cx, cx);
        let mut items = Vec::new();

        for flow_text in &render.texts {
            let ending = flow_text.end.map(|ix| &self.children[ix]);
            let state = ending.map_or(&self.state, |child| &child.state);
            if !flow_text.text.is_empty()
                && let Ok(mut state) = state.lock()
            {
                state.set_text(flow_text.text.clone());
            }
            if !flow_text.text.is_empty() {
                items.push(InlineFlowItem::Text {
                    state: state.clone(),
                    text: flow_text.text.clone(),
                    links: flow_text.links.clone(),
                    highlights: flow_text.highlights.clone(),
                });
            }

            let Some(child) = ending else {
                continue;
            };
            if let Some(image) = &child.image {
                items.push(InlineFlowItem::Image {
                    source: node_cx.image_source(image),
                    link: image.link.as_ref().and_then(|link| node_cx.link(link, cx)),
                    title: image.title(),
                    alt: image.alt.clone().unwrap_or_default(),
                    width: image.width,
                    height: image.height,
                    vertical_align: image.vertical_align,
                });
            }
        }

        items
    }

    fn flow_render(&self, node_cx: &NodeContext, cx: &App) -> Arc<FlowRender> {
        let cached = self
            .render_cache
            .flow
            .lock()
            .ok()
            .and_then(|cache| cache.clone());
        if let Some(cached) = cached
            && cached.is_current(node_cx, cx)
        {
            return cached;
        }

        let mut texts = Vec::new();
        let mut written = Vec::new();
        let mut text = String::new();
        let mut highlights: Vec<(Range<usize>, InlineHighlight)> = vec![];
        let mut links: Vec<(Range<usize>, LinkMark)> = vec![];
        let mut offset = 0;
        for (ix, inline_node) in self.children.iter().enumerate() {
            text.push_str(&inline_node.text);
            if inline_node.image.is_some() {
                texts.push(FlowText {
                    end: Some(ix),
                    text: std::mem::take(&mut text).into(),
                    highlights: std::mem::take(&mut highlights).into(),
                    links: std::mem::take(&mut links).into(),
                });
                offset = 0;
                continue;
            }

            let mut node_highlights = vec![];
            for (range, style) in &inline_node.marks {
                let inner_range = (offset + range.start)..(offset + range.end);
                let mut highlight = mark_highlight(style, node_cx, cx);
                if let Some(link_mark) = &style.link {
                    let link = node_cx.link(link_mark, cx);
                    if let Some(link) = &link {
                        highlight.style.color = Some(node_cx.style.link());
                        highlight.style.underline = Some(link_underline(&node_cx.style));
                        links.push((inner_range.clone(), link.clone()));
                    }
                    written.push((link_mark.clone(), link));
                }
                node_highlights.push((inner_range, highlight));
            }
            append_node_highlights(&mut highlights, node_highlights);
            offset += inline_node.text.len();
        }
        texts.push(FlowText {
            end: None,
            text: text.into(),
            highlights: highlights.into(),
            links: links.into(),
        });

        let render = Arc::new(FlowRender {
            style: RenderStyle::new(node_cx, cx),
            texts,
            links: written,
        });
        if let Ok(mut cache) = self.render_cache.flow.lock() {
            *cache = Some(render.clone());
        }
        render
    }
}

fn block_element_id(kind: &'static str, span: Option<Span>, ix: usize) -> ElementId {
    (kind, span.map_or(ix, |span| span.start)).into()
}

fn link_underline(style: &TextViewStyle) -> gpui::UnderlineStyle {
    gpui::UnderlineStyle {
        thickness: px(1.),
        color: Some(style.link().opacity(0.4)),
        ..Default::default()
    }
}

fn body_font_size(node_cx: &NodeContext, window: &Window) -> Pixels {
    if node_cx.body_font_size > Pixels::ZERO {
        node_cx.body_font_size
    } else {
        window.text_style().font_size.to_pixels(window.rem_size())
    }
}

fn heading_metrics(level: u8) -> (f32, f32, f32) {
    match level {
        1 => (1.8, 1.25, 1.1),
        2 => (4. / 3., 1.35, 1.6),
        3 => (17. / 15., 1.35, 1.4),
        4 => (1., 1.35, 1.4),
        5 => (14. / 15., 1.35, 1.4),
        _ => (13. / 15., 1.35, 1.4),
    }
}

const HEADING_BOTTOM_GAP: f32 = 0.35;

fn heading_size(level: u8, node_cx: &NodeContext, window: &Window) -> Pixels {
    node_cx.style.heading(level).text.font_size.map_or_else(
        || body_font_size(node_cx, window) * heading_metrics(level).0,
        |size| size.to_pixels(window.rem_size()),
    )
}

fn rule_space(body_font_size: Pixels) -> Pixels {
    body_font_size * 1.6
}

fn block_gap(options: &NodeRenderOptions, style: &TextViewStyle) -> Rems {
    if options.in_list || options.is_last {
        rems(0.)
    } else {
        style.paragraph_gap()
    }
}

fn gapped(block: AnyElement, gap: Rems) -> AnyElement {
    if gap.is_zero() {
        block
    } else {
        div().pb(gap).child(block).into_any_element()
    }
}

struct TableColumn {
    max: f32,
    min: f32,
    divider: f32,
}

fn table_cell_padding_x(style: &TextViewStyle, rem_size: Pixels) -> f32 {
    let padding = &style.table_cell().padding;
    let side = |length: Option<DefiniteLength>| match length {
        Some(DefiniteLength::Absolute(length)) => f32::from(length.to_pixels(rem_size)),
        _ => CELL_PAD_PX / 2.,
    };
    side(padding.left) + side(padding.right)
}

const CELL_PAD_PX: f32 = 24.0;
const CELL_MIN_PX: f32 = 48.0;
const CELL_BORDER_PX: f32 = 1.0;

fn measure_table_columns(
    table: &Table,
    col_count: usize,
    node_cx: &NodeContext,
    window: &mut Window,
    cx: &mut App,
) -> Vec<f32> {
    let text_styles = TableTextStyles::new(&node_cx.style, window);
    let rem_size = window.rem_size();
    let mono_family = cx.theme().tokens.typography.mono;
    let inline_code = node_cx.style.inline_code_highlight();
    let cached = table.column_widths_cache.0.lock().ok().and_then(|cache| {
        cache
            .as_ref()
            .filter(|cached| {
                cached.widths.len() == col_count
                    && cached.text_styles == text_styles
                    && cached.rem_size == rem_size
                    && cached.mono_family == mono_family
                    && cached.inline_code == inline_code
                    && cached.text_system == text_system_id(window)
            })
            .cloned()
    });
    let measured = cached.unwrap_or_else(|| {
        let (widths, custom_cells) =
            measure_table_text_columns(table, col_count, &text_styles, node_cx, window, cx);
        let measured = Arc::new(TableColumnWidths {
            text_system: text_system_id(window),
            text_styles: text_styles.clone(),
            rem_size,
            mono_family,
            inline_code,
            widths,
            custom_cells,
        });
        if let Ok(mut cache) = table.column_widths_cache.0.lock() {
            *cache = Some(measured.clone());
        }
        measured
    });

    let mut col_w = measured.widths.clone();
    for &(row_ix, ix) in &measured.custom_cells {
        let cell = &table.children[row_ix].children[ix];
        let items = cell.children.inline_flow_items(node_cx, cx);
        let style = text_styles.row_refinement(row_ix).clone();
        let width = window.with_text_style(Some(style), |window| {
            super::inline_flow::intrinsic_width(&items, window, cx)
        });
        let border = if ix + 1 < col_count {
            CELL_BORDER_PX
        } else {
            0.
        };
        col_w[ix] = col_w[ix].max(f32::from(width) + CELL_PAD_PX + border);
    }
    col_w
}

fn measure_table_text_columns(
    table: &Table,
    col_count: usize,
    text_styles: &TableTextStyles,
    node_cx: &NodeContext,
    window: &mut Window,
    cx: &mut App,
) -> (Vec<f32>, Vec<(usize, usize)>) {
    let mut col_w = vec![CELL_MIN_PX; col_count];
    let mut custom_cells = Vec::new();
    for (row_ix, row) in table.children.iter().enumerate() {
        let text_style = text_styles.row(row_ix);
        let font_size = text_style.font_size.to_pixels(window.rem_size());
        for (ix, cell) in row.children.iter().enumerate() {
            let Some(slot) = col_w.get_mut(ix) else {
                continue;
            };
            if cell
                .children
                .children
                .iter()
                .any(|node| node.image.is_some())
            {
                custom_cells.push((row_ix, ix));
                continue;
            }
            let text = cell.children.text();
            let highlights = cell.children.inline_highlights(node_cx, cx);
            let mut w = 0.0_f32;
            let mut line_start = 0;
            for line in text.split('\n') {
                let start = line_start + (line.len() - line.trim_start().len());
                let line_end = line_start + line.len();
                line_start = line_end + 1;
                let line = line.trim();
                if line.is_empty() {
                    continue;
                }
                let end = start + line.len();
                let line_highlights = highlights
                    .iter()
                    .filter_map(|(range, highlight)| {
                        let clipped = range.start.max(start)..range.end.min(end);
                        (clipped.start < clipped.end).then(|| {
                            (
                                clipped.start - start..clipped.end - start,
                                highlight.clone(),
                            )
                        })
                    })
                    .collect::<Vec<_>>();
                let mut line_w = gpui::Pixels::ZERO;
                for (range, scale) in
                    text_size_ranges(line.len(), &line_highlights, font_size, window.rem_size())
                {
                    let highlights = slice_ranges(
                        &line_highlights,
                        range.start,
                        range.end,
                        |range, highlight| (range, highlight.clone()),
                    );
                    let insets = code_insets(&highlights, font_size * scale, window.rem_size());
                    line_w += insets.left + insets.right;
                    let runs = text_runs(range.len(), text_style, &highlights);
                    line_w += window
                        .text_system()
                        .layout_line(&line[range], font_size * scale, &runs, None)
                        .width;
                }
                w = w.max(f32::from(line_w));
            }
            let border = if ix + 1 < col_count {
                CELL_BORDER_PX
            } else {
                0.
            };
            *slot = slot.max(w + CELL_PAD_PX + border);
        }
    }
    (col_w, custom_cells)
}

impl Paragraph {
    fn to_markdown(&self) -> String {
        let mut text = self
            .children
            .iter()
            .map(|text_node| {
                let mut text = text_node.text.to_string();
                for (range, style) in &text_node.marks {
                    if style.bold {
                        text = format!("**{}**", &text_node.text[range.clone()]);
                    }
                    if style.italic {
                        text = format!("*{}*", &text_node.text[range.clone()]);
                    }
                    if style.strikethrough {
                        text = format!("~~{}~~", &text_node.text[range.clone()]);
                    }
                    if style.code {
                        text = format!("`{}`", &text_node.text[range.clone()]);
                    }
                    if style.highlight.is_some() {
                        text = format!("=={}==", &text_node.text[range.clone()]);
                    }
                    if style.script.is_some() {
                        text = wrap_with_mark(&text_node.text[range.clone()], style);
                        continue;
                    }
                    if let Some(link) = &style.link {
                        text = format!("[{}]({})", &text_node.text[range.clone()], link.url);
                    }
                }

                if let Some(image) = &text_node.image {
                    let alt = image.alt.clone().unwrap_or_default();
                    let title = image
                        .title
                        .clone()
                        .map_or(String::new(), |t| format!(" \"{}\"", t));
                    text.push_str(&format!("![{}]({}{})", alt, image.url, title))
                }

                text
            })
            .collect::<Vec<_>>()
            .join("");

        text.push_str("\n\n");
        text
    }
}

impl BlockNode {
    #[allow(dead_code)]
    pub(crate) fn to_markdown(&self) -> String {
        match self {
            BlockNode::Root { children, .. } => children
                .iter()
                .map(|child| child.to_markdown())
                .collect::<Vec<_>>()
                .join("\n\n"),
            BlockNode::Paragraph(paragraph) => paragraph.to_markdown(),
            BlockNode::Heading {
                level, children, ..
            } => {
                let hashes = "#".repeat(*level as usize);
                format!("{} {}", hashes, children.to_markdown())
            }
            BlockNode::Blockquote { children, .. } => {
                let content = children
                    .iter()
                    .map(|child| child.to_markdown())
                    .collect::<Vec<_>>()
                    .join("\n\n");

                content
                    .lines()
                    .map(|line| format!("> {}", line))
                    .collect::<Vec<_>>()
                    .join("\n")
            }
            BlockNode::Surface { name, children, .. } => {
                let content = children
                    .iter()
                    .map(|child| child.to_markdown())
                    .collect::<Vec<_>>()
                    .join("\n\n");
                quoted_source(Some(name), &content)
            }
            BlockNode::List {
                children,
                ordered,
                start,
                ..
            } => children
                .iter()
                .enumerate()
                .map(|(i, child)| {
                    let prefix = if *ordered {
                        format!("{}. ", ordered_list_ordinal(*start, i))
                    } else {
                        "- ".to_string()
                    };
                    format!("{}{}", prefix, child.to_markdown())
                })
                .collect::<Vec<_>>()
                .join("\n"),
            BlockNode::ListItem {
                children, checked, ..
            } => {
                let checkbox = if let Some(checked) = checked {
                    if *checked { "[x] " } else { "[ ] " }
                } else {
                    ""
                };
                format!(
                    "{}{}",
                    checkbox,
                    children
                        .iter()
                        .map(|child| child.to_markdown())
                        .collect::<Vec<_>>()
                        .join("\n")
                )
            }
            BlockNode::CodeBlock(code_block) => {
                format!(
                    "```{}\n{}\n```",
                    code_block.lang.clone().unwrap_or_default(),
                    code_block.code()
                )
            }
            BlockNode::Table(table) => table.to_markdown(),
            BlockNode::Break { .. } => "\n".to_string(),
            BlockNode::HorizontalRule { .. } => "---".to_string(),
            BlockNode::Custom { node, .. } => node.to_markdown(),
            BlockNode::Definition {
                identifier,
                url,
                title,
                ..
            } => {
                if let Some(title) = title {
                    format!("[{}]: {} \"{}\"", identifier, url, title)
                } else {
                    format!("[{}]: {}", identifier, url)
                }
            }
            BlockNode::Unknown { .. } => "".to_string(),
        }
        .trim()
        .to_string()
    }
}

impl BlockNode {
    #[allow(clippy::too_many_arguments)]
    fn render_list_item_row(
        content: AnyElement,
        ix: usize,
        options: NodeRenderOptions,
        checked: Option<bool>,
        task_toggle: Option<(Arc<TaskToggleHandlerFn>, TaskToggleEvent)>,
        style: &TextViewStyle,
        line_height: Pixels,
        indent: Pixels,
    ) -> Div {
        h_flex()
            .w_full()
            .min_w_0()
            .relative()
            .items_start()
            .content_start()
            .when(!options.todo && checked.is_none(), |this| {
                this.child(
                    div()
                        .flex_none()
                        .min_w(indent)
                        .pr(indent * 0.3)
                        .text_right()
                        .text_color(style.muted_foreground())
                        .refine_style(style.list_style())
                        .child(
                            list_item_prefix(
                                ix,
                                options.list_start,
                                options.ordered,
                                options.depth,
                            )
                            .trim_end()
                            .to_string(),
                        ),
                )
            })
            .when_some(checked, |this, checked| {
                let check_svg = if style.is_dark() {
                    CHECK_SVG_DARK
                } else {
                    CHECK_SVG_LIGHT
                };
                this.child(
                    div()
                        .flex()
                        .mr_2()
                        .h(line_height)
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .flex()
                                .size(rems(0.9375))
                                .items_center()
                                .justify_center()
                                .rounded(px(4.))
                                .border(px(1.5))
                                .border_color(
                                    style
                                        .list_style()
                                        .text
                                        .color
                                        .unwrap_or(style.muted_foreground()),
                                )
                                .when(checked, |this| {
                                    this.bg(style.link()).border_color(style.link()).child(
                                        img(Arc::new(Image::from_bytes(
                                            ImageFormat::Svg,
                                            check_svg.to_vec(),
                                        )))
                                        .size(rems(0.75)),
                                    )
                                }),
                        )
                        .map(|checkbox| match task_toggle {
                            Some((handler, event)) => checkbox
                                .id(("task-toggle", event.item_range().start))
                                .on_click(move |_, window, cx| {
                                    crate::base::TextSelection::end(window, cx);
                                    cx.stop_propagation();
                                    handler(&event, window, cx);
                                })
                                .into_any_element(),
                            None => checkbox.into_any_element(),
                        }),
                )
            })
            .child(
                div()
                    .flex_auto()
                    .min_w_0()
                    .overflow_hidden()
                    .when(checked == Some(true), |this| {
                        this.text_color(style.muted_foreground())
                    })
                    .child(content),
            )
    }

    fn render_list_item(
        item: &BlockNode,
        ix: usize,
        options: NodeRenderOptions,
        node_cx: &NodeContext,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        match item {
            BlockNode::ListItem {
                children,
                spread,
                checked,
                task_marker,
                span,
            } => {
                let body = body_font_size(node_cx, window);
                let indent = body * 1.4;
                let task_toggle = match (&node_cx.task_toggle_handler, checked, span, task_marker) {
                    (Some(handler), Some(checked), Some(item), Some(marker)) => Some((
                        handler.clone(),
                        TaskToggleEvent::new(
                            !checked,
                            item.start..item.end,
                            marker.start..marker.end,
                        ),
                    )),
                    _ => None,
                };
                div()
                    .w_full()
                    .min_w_0()
                    .when(ix > 0, |this| this.pt(body * 0.25))
                    .when(*spread, |this| this.child(div()))
                    .children({
                        let mut items: Vec<Div> = Vec::with_capacity(children.len());

                        for (child_ix, child) in children.iter().enumerate() {
                            match child {
                                BlockNode::Paragraph { .. } => {
                                    let continuation = child_ix > 0;
                                    let last_not_list = continuation
                                        && !matches!(
                                            children[child_ix - 1],
                                            BlockNode::List { .. }
                                        );

                                    let text = child.render_block(
                                        NodeRenderOptions {
                                            depth: options.depth + 1,
                                            todo: checked.is_some(),
                                            is_last: true,
                                            ..options
                                        },
                                        node_cx,
                                        window,
                                        cx,
                                    );

                                    if last_not_list {
                                        if let Some(preceding_row) = items.pop() {
                                            items.push(
                                                div().child(preceding_row).child(
                                                    div()
                                                        .w_full()
                                                        .pl(indent)
                                                        .overflow_hidden()
                                                        .child(text),
                                                ),
                                            );
                                            continue;
                                        }
                                    }

                                    if continuation {
                                        items.push(
                                            div()
                                                .w_full()
                                                .min_w_0()
                                                .pl(indent)
                                                .overflow_hidden()
                                                .child(text),
                                        );
                                        continue;
                                    }

                                    items.push(Self::render_list_item_row(
                                        text,
                                        ix,
                                        options,
                                        *checked,
                                        task_toggle.clone(),
                                        &node_cx.style,
                                        window.line_height(),
                                        indent,
                                    ));
                                }
                                BlockNode::List { .. } => {
                                    items.push(div().ml(indent).child(child.render_block(
                                        NodeRenderOptions {
                                            depth: options.depth + 1,
                                            todo: checked.is_some(),
                                            is_last: true,
                                            ..options
                                        },
                                        node_cx,
                                        window,
                                        cx,
                                    )));
                                }
                                BlockNode::Root { .. }
                                | BlockNode::Heading { .. }
                                | BlockNode::Blockquote { .. }
                                | BlockNode::Surface { .. }
                                | BlockNode::CodeBlock(_)
                                | BlockNode::Custom { .. }
                                | BlockNode::Table(_)
                                | BlockNode::HorizontalRule { .. } => {
                                    let block = child.render_block(
                                        NodeRenderOptions {
                                            depth: options.depth + 1,
                                            todo: checked.is_some(),
                                            is_last: true,
                                            ..options
                                        },
                                        node_cx,
                                        window,
                                        cx,
                                    );

                                    if child_ix == 0 {
                                        items.push(Self::render_list_item_row(
                                            block,
                                            ix,
                                            options,
                                            *checked,
                                            task_toggle.clone(),
                                            &node_cx.style,
                                            window.line_height(),
                                            indent,
                                        ));
                                    } else {
                                        items.push(
                                            div()
                                                .w_full()
                                                .min_w_0()
                                                .pl(indent)
                                                .overflow_hidden()
                                                .child(block),
                                        );
                                    }
                                }
                                BlockNode::ListItem { .. }
                                | BlockNode::Break { .. }
                                | BlockNode::Definition { .. }
                                | BlockNode::Unknown => {}
                            }
                        }
                        items
                    })
                    .into_any_element()
            }
            _ => div().into_any_element(),
        }
    }

    fn render_table(
        item: &BlockNode,
        options: &NodeRenderOptions,
        node_cx: &NodeContext,
        text_size: Pixels,
        window: &mut Window,
        cx: &mut App,
    ) -> impl IntoElement {
        const CELL_WRAP_MAX_LINES: f32 = 2.0;
        const CELL_WRAP_MIN_PX: f32 = 160.0;
        const CELL_WRAP_MAX_PX: f32 = 480.0;
        const TABLE_BORDER_PX: f32 = 2.0;

        let table = match item {
            BlockNode::Table(table) => table,
            _ => return div().into_any_element(),
        };

        let style = &node_cx.style;
        let col_count = table
            .children
            .iter()
            .map(|row| row.children.len())
            .max()
            .unwrap_or(0);
        let col_w = measure_table_columns(table, col_count, node_cx, window, cx);
        let scroll = matches!(style.table().overflow.x, Some(Overflow::Scroll));
        let nowrap = style.table_cell().text.white_space == Some(WhiteSpace::Nowrap);
        let rem_size = window.rem_size();
        let wrap_min_px = f32::from(rems(4.).to_pixels(rem_size));
        let padding_delta = table_cell_padding_x(style, rem_size) - CELL_PAD_PX;
        let scale_factor = window.scale_factor();
        let device_ceil = |width: f32| (width * scale_factor).ceil() / scale_factor;
        let columns: Vec<TableColumn> = col_w
            .iter()
            .enumerate()
            .map(|(ix, &w)| {
                let w = w + padding_delta;
                let floor = if scroll && nowrap {
                    w
                } else if scroll {
                    (w / CELL_WRAP_MAX_LINES)
                        .clamp(CELL_WRAP_MIN_PX, CELL_WRAP_MAX_PX)
                        .min(w)
                } else {
                    w.min(wrap_min_px)
                };
                let divider = if ix + 1 < col_count {
                    CELL_BORDER_PX
                } else {
                    0.
                };
                let max = device_ceil(w - divider);
                TableColumn {
                    min: device_ceil(floor - divider).min(max),
                    max,
                    divider,
                }
            })
            .collect();

        let rows = Self::render_table_rows(table, &columns, node_cx, window, cx);
        let frame = StyleRefinement::default()
            .text_size(text_size)
            .bg(style
                .table_background()
                .unwrap_or(cx.theme().tokens.colors.surface))
            .border_1()
            .border_color(style.border())
            .refine_style(style.table());
        let body = if scroll {
            let scroll_handle = window
                .use_keyed_state(
                    block_element_id("table-scroll", table.span, options.ix),
                    cx,
                    |_, _| ScrollHandle::default(),
                )
                .read(cx)
                .clone();
            let min_total_w = columns
                .iter()
                .map(|column| column.min + column.divider)
                .sum::<f32>()
                + TABLE_BORDER_PX;
            horizontal_scroll_area(
                block_element_id("table", table.span, options.ix),
                &scroll_handle,
                &frame,
                div().min_w_full().w(px(min_total_w)).children(rows),
            )
            .into_any_element()
        } else {
            div()
                .id(block_element_id("table", table.span, options.ix))
                .w_full()
                .overflow_hidden()
                .refine_style(&frame)
                .children(rows)
                .into_any_element()
        };

        div()
            .pb(block_gap(options, style))
            .w_full()
            .child(body)
            .children(node_cx.table_actions.clone().map(|f| {
                div()
                    .id(block_element_id("table-actions", table.span, options.ix))
                    .mt_1()
                    .child(f(&table.cached_table_data(), window, cx))
            }))
            .into_any_element()
    }

    fn table_row_corner_radii(style: &TextViewStyle, window: &Window) -> [Option<Pixels>; 4] {
        let rem_size = window.rem_size();
        let inset = |radius: Option<gpui::AbsoluteLength>| {
            radius.map(|radius| (radius.to_pixels(rem_size) - px(1.)).max(px(0.)))
        };
        let radii = &style.table().corner_radii;
        [
            inset(radii.top_left),
            inset(radii.top_right),
            inset(radii.bottom_left),
            inset(radii.bottom_right),
        ]
    }

    fn render_table_rows(
        table: &Table,
        columns: &[TableColumn],
        node_cx: &NodeContext,
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<AnyElement> {
        const CELL_GROW: f32 = 1e6;
        const SLACK_GROW: f32 = 1.0;

        let style = &node_cx.style;
        let col_count = columns.len();
        let total_w = columns.iter().map(|column| column.max).sum::<f32>().max(1.);
        let mut slack_style = StyleRefinement::default();
        slack_style.background = style.table_cell().background.clone();
        slack_style.border_color = style.table_cell().border_color;
        let slack = |grow: f32| {
            div()
                .flex_basis(px(0.))
                .flex_grow(grow)
                .flex_shrink(0.)
                .border_color(style.border())
                .refine_style(&slack_style)
        };

        let row_count = table.children.len();
        let [top_left, top_right, bottom_left, bottom_right] =
            Self::table_row_corner_radii(style, window);
        let mut rows = Vec::with_capacity(row_count);
        let mut cell_ordinal = 0;
        for (row_ix, row) in table.children.iter().enumerate() {
            let mut cells = Vec::with_capacity(col_count * 2);
            for (ix, column) in columns.iter().enumerate() {
                let is_last_col = ix + 1 == col_count;
                let align = table.column_align(ix);
                let content = row.children.get(ix).map(|cell| {
                    let leaf_key = table
                        .span
                        .map(|span| TextLeafKey::table_cell(span.start, cell_ordinal));
                    cell_ordinal += 1;
                    cell.children.render(leaf_key, node_cx, window, cx)
                });

                let grow = SLACK_GROW * column.max / total_w;
                let (lead, trail) = match align {
                    ColumnumnAlign::None | ColumnumnAlign::Left => (0., grow),
                    ColumnumnAlign::Center => (grow / 2., grow / 2.),
                    ColumnumnAlign::Right => (grow, 0.),
                };
                if lead > 0. {
                    cells.push(slack(lead).into_any_element());
                }
                cells.push(
                    TableCellElement(
                        div()
                            .flex_basis(px(0.))
                            .flex_grow(CELL_GROW)
                            .min_w(px(column.min))
                            .max_w(px(column.max))
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .justify_center()
                            .when(align == ColumnumnAlign::Center, |this| this.items_center())
                            .when(align == ColumnumnAlign::Right, |this| this.items_end())
                            .px_3()
                            .py(px(7.))
                            .refine_style(&style.table_cell())
                            .children(content)
                            .into_any_element(),
                    )
                    .into_any_element(),
                );
                if trail > 0. || !is_last_col {
                    cells.push(
                        slack(trail)
                            .when(!is_last_col, |this| this.border_r_1())
                            .into_any_element(),
                    );
                }
            }
            rows.push(
                div()
                    .id(("row", row_ix))
                    .w_full()
                    .when(row_ix < row_count - 1, |this| this.border_b_1())
                    .border_color(style.border())
                    .flex()
                    .flex_row()
                    .when(row_ix == 0, |this| {
                        this.bg(style.code_background())
                            .text_color(style.foreground())
                            .when_some(top_left, |this, radius| this.rounded_tl(radius))
                            .when_some(top_right, |this, radius| this.rounded_tr(radius))
                            .refine_style(&style.table_head())
                    })
                    .when(row_ix + 1 == row_count, |this| {
                        this.when_some(bottom_left, |this, radius| this.rounded_bl(radius))
                            .when_some(bottom_right, |this, radius| this.rounded_br(radius))
                    })
                    .when_some(
                        style.table_row_hover().filter(|_| row_ix > 0),
                        |this, color| this.hover(|this| this.bg(color)),
                    )
                    .children(cells)
                    .into_any_element(),
            );
        }
        rows
    }

    pub(crate) fn render_block(
        &self,
        options: NodeRenderOptions,
        node_cx: &NodeContext,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let mb = block_gap(&options, &node_cx.style);

        match self {
            BlockNode::Root {
                children,
                align,
                indent,
                ..
            } => div()
                .when_some(*align, |this, align| this.text_align(align))
                .when(*indent, |this| {
                    this.pl(body_font_size(node_cx, window) * 1.4)
                })
                .children(children.into_iter().enumerate().map(move |(ix, node)| {
                    let (is_first, prev) = match flow_position(children, ix) {
                        (true, _) => (options.is_first, options.prev),
                        (false, prev) => (false, prev),
                    };
                    node.render_block(
                        NodeRenderOptions {
                            ix,
                            is_first,
                            prev,
                            is_last: options.is_last && ix + 1 == children.len(),
                            ..options
                        },
                        node_cx,
                        window,
                        cx,
                    )
                }))
                .into_any_element(),
            BlockNode::Paragraph(paragraph) => gapped(
                paragraph.render(
                    paragraph.span.map(|span| TextLeafKey::block(span.start)),
                    node_cx,
                    window,
                    cx,
                ),
                mb,
            ),
            BlockNode::Heading {
                level,
                children,
                span,
            } => {
                let (_, line_height, section_gap) = heading_metrics(*level);
                let refinement = node_cx.style.heading(*level);
                let text_size = heading_size(*level, node_cx, window);
                let top = if options.is_first || options.depth > 0 {
                    px(0.)
                } else {
                    match options.prev {
                        PrevBlock::Heading(_) => text_size * 0.25,
                        PrevBlock::Rule => (text_size * section_gap
                            - rule_space(body_font_size(node_cx, window)))
                        .max(px(0.)),
                        PrevBlock::Other => (text_size * section_gap
                            - node_cx.style.paragraph_gap().to_pixels(window.rem_size()))
                        .max(px(0.)),
                    }
                };
                let bottom = if options.is_last {
                    px(0.)
                } else {
                    text_size * HEADING_BOTTOM_GAP
                };

                div()
                    .pt(top)
                    .pb(bottom)
                    .whitespace_normal()
                    .text_size(text_size)
                    .line_height(relative(line_height))
                    .font_weight(FontWeight::SEMIBOLD)
                    .when(*level >= 6, |this| {
                        this.text_color(node_cx.style.muted_foreground())
                    })
                    .refine_style(&refinement)
                    .child(children.render(
                        span.map(|span| TextLeafKey::block(span.start)),
                        node_cx,
                        window,
                        cx,
                    ))
                    .into_any_element()
            }
            BlockNode::Blockquote { children, .. } => gapped(
                div()
                    .w_full()
                    .text_color(node_cx.style.muted_foreground())
                    .border_l_2()
                    .border_color(node_cx.style.border())
                    .pl(body_font_size(node_cx, window) * 0.9)
                    .refine_style(node_cx.style.blockquote_style())
                    .children({
                        let children_len = children.len();
                        children.into_iter().enumerate().map(move |(index, c)| {
                            let is_last = index == children_len - 1;
                            let (is_first, prev) = flow_position(children, index);
                            window.with_text_style(
                                Some(node_cx.style.blockquote_style().text.clone()),
                                |window| {
                                    c.render_block(
                                        NodeRenderOptions {
                                            is_first,
                                            prev,
                                            ..options.is_last(is_last)
                                        },
                                        node_cx,
                                        window,
                                        cx,
                                    )
                                },
                            )
                        })
                    })
                    .into_any_element(),
                mb,
            ),
            BlockNode::Surface { name, children, .. } => {
                if children.iter().all(Self::draws_nothing) {
                    return div().into_any_element();
                }
                let mut container = node_cx
                    .markdown_extensions
                    .render_block_surface(name, window, cx)
                    .unwrap_or_else(div)
                    .map(|mut this| {
                        let style = this.style();
                        let unset_width = style.size.width.is_none();
                        let unset_min_width = style.min_size.width.is_none();
                        this.when(unset_width, |this| this.w_full())
                            .when(unset_min_width, |this| this.min_w_0())
                    });
                let text_style = container.style().text.clone();
                let blocks = window.with_text_style(Some(text_style), |window| {
                    children
                        .iter()
                        .enumerate()
                        .map(|(ix, child)| {
                            let (is_first, prev) = flow_position(children, ix);
                            child.render_block(
                                NodeRenderOptions {
                                    is_first,
                                    prev,
                                    ..options
                                        .is_last(children[ix + 1..].iter().all(Self::draws_nothing))
                                },
                                node_cx,
                                window,
                                cx,
                            )
                        })
                        .collect::<Vec<_>>()
                });
                gapped(container.children(blocks).into_any_element(), mb)
            }
            BlockNode::List {
                children,
                ordered,
                start,
                ..
            } => div()
                .w_full()
                .min_w_0()
                .pb(mb)
                .children({
                    let mut items = Vec::with_capacity(children.len());
                    let mut item_index = 0;
                    for (ix, item) in children.into_iter().enumerate() {
                        let is_item = item.is_list_item();

                        items.push(Self::render_list_item(
                            item,
                            item_index,
                            NodeRenderOptions {
                                ix,
                                ordered: *ordered,
                                list_start: *start,
                                ..options
                            },
                            node_cx,
                            window,
                            cx,
                        ));

                        if is_item {
                            item_index += 1;
                        }
                    }
                    items
                })
                .into_any_element(),
            BlockNode::CodeBlock(code_block) => code_block.render(&options, node_cx, window, cx),
            BlockNode::Custom { node, state } => {
                let inner = match node_cx.markdown_extensions.render_block(node, window, cx) {
                    Some(rendered) => rendered,
                    None => div().child(node.as_text().to_string()).into_any_element(),
                };

                div()
                    .pb(mb)
                    .child(CustomBlockElement {
                        content: inner,
                        state: state.clone(),
                    })
                    .into_any_element()
            }
            BlockNode::Table { .. } => {
                let text_size = body_font_size(node_cx, window) * (14. / 15.);
                window.with_text_style(
                    Some(TextStyleRefinement {
                        font_size: Some(text_size.into()),
                        ..Default::default()
                    }),
                    |window| {
                        Self::render_table(self, &options, node_cx, text_size, window, cx)
                            .into_any_element()
                    },
                )
            }
            BlockNode::HorizontalRule { .. } => {
                let space = rule_space(body_font_size(node_cx, window));
                let top = if options.is_first || options.depth > 0 {
                    px(0.)
                } else {
                    let above = match options.prev {
                        PrevBlock::Rule => space,
                        PrevBlock::Heading(level) => {
                            heading_size(level, node_cx, window) * HEADING_BOTTOM_GAP
                        }
                        PrevBlock::Other => {
                            node_cx.style.paragraph_gap().to_pixels(window.rem_size())
                        }
                    };
                    (space - above).max(px(0.))
                };
                div()
                    .pt(top)
                    .when(!options.is_last, |this| this.pb(space))
                    .child(div().bg(node_cx.style.border()).h(px(1.)))
                    .into_any_element()
            }
            BlockNode::Break { .. } => div().into_any_element(),
            BlockNode::Unknown { .. } | BlockNode::Definition { .. } => div().into_any_element(),
            _ => {
                if cfg!(debug_assertions) {
                    tracing::warn!("unknown implementation: {:?}", self);
                }

                div().into_any_element()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detaching_block_nodes_creates_fresh_live_states() {
        let paragraph = Paragraph::new("text".into());
        let paragraph_state = paragraph.state.clone();
        let inline_state = paragraph.children[0].state.clone();
        let code = CodeBlock::from_code("fn main() {}", Some("rust"));
        let code_state = code.state.clone();
        let custom = BlockNode::Custom {
            node: MarkdownNode::new("custom", ()),
            state: BlockState::default(),
        };
        let custom_state = match &custom {
            BlockNode::Custom { state, .. } => {
                state.set_selection(Some(BlockSelection::Full));
                state.selection.clone()
            }
            _ => unreachable!(),
        };

        let detached_paragraph = paragraph.detached_states();
        let detached_code = code.detached_states();
        let detached_custom = custom.detached_states();

        assert!(!Arc::ptr_eq(&paragraph_state, &detached_paragraph.state));
        assert!(!Arc::ptr_eq(
            &inline_state,
            &detached_paragraph.children[0].state
        ));
        assert_eq!(detached_code.code(), code.code());
        assert!(!Arc::ptr_eq(&code_state, &detached_code.state));
        let BlockNode::Custom { state, .. } = detached_custom else {
            unreachable!()
        };
        assert!(!Arc::ptr_eq(&custom_state, &state.selection));
        assert!(!state.is_selected());
    }
}
