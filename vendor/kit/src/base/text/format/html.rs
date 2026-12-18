use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{DefiniteLength, Hsla, SharedString, TextAlign, px, relative};
use html5ever::tendril::TendrilSink;
use html5ever::{LocalName, ParseOpts, local_name, parse_document};
use markup5ever_rcdom::{Node, NodeData, RcDom};

use crate::base::text::document::ParsedDocument;
use crate::base::text::node::{
    self, BlockNode, CodeBlock, ImageNode, InlineNode, LinkMark, NodeContext, Paragraph, Span,
    Table, TableRow, TextMark, VerticalAlign,
};

const BLOCK_ELEMENTS: [&str; 36] = [
    "html",
    "body",
    "head",
    "address",
    "article",
    "aside",
    "blockquote",
    "details",
    "summary",
    "dialog",
    "div",
    "dl",
    "dt",
    "dd",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "form",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hr",
    "main",
    "nav",
    "ol",
    "p",
    "section",
    "table",
    "ul",
    "style",
    "script",
];

/// A paragraph under construction. A literal line feed is content; only a
/// trailing HTML break is removed when the complete text block is taken.
#[derive(Default)]
struct HtmlParagraph {
    content: Paragraph,
    ends_with_break: bool,
}

impl HtmlParagraph {
    fn push(&mut self, node: InlineNode) {
        self.content.push(node);
        self.ends_with_break = false;
    }

    fn push_str(&mut self, text: &str) {
        if !text.is_empty() {
            self.content.push_str(text);
            self.ends_with_break = false;
        }
    }

    fn push_image(&mut self, image: ImageNode) {
        self.push(InlineNode::image(image));
    }

    fn push_break(&mut self) {
        self.content.push(InlineNode::new("\n"));
        self.ends_with_break = true;
    }

    fn take(&mut self) -> Paragraph {
        if self.ends_with_break {
            trim_trailing_break(&mut self.content);
        }
        self.ends_with_break = false;
        self.content.take()
    }
}

/// Parse HTML into AST Node.
pub(crate) fn parse(source: &str, cx: &mut NodeContext) -> Result<ParsedDocument, SharedString> {
    let opts = ParseOpts {
        ..Default::default()
    };

    let bytes = cleanup_html(&source);
    let mut cursor = std::io::Cursor::new(bytes);
    // Ref
    // https://github.com/servo/html5ever/blob/main/rcdom/examples/print-rcdom.rs
    let dom = parse_document(RcDom::default(), opts)
        .from_utf8()
        .read_from(&mut cursor)
        .map_err(|e| SharedString::from(format!("{:?}", e)))?;

    let mut paragraph = HtmlParagraph::default();
    // NOTE: The outer paragraph is not used.
    let node: BlockNode =
        parse_node(&dom.document, &mut paragraph, cx).unwrap_or(BlockNode::Unknown);
    let node = node.compact();

    Ok(ParsedDocument {
        source: source.to_string().into(),
        footnotes: None,
        blocks: Arc::new(vec![node]),
    })
}

fn cleanup_html(source: &str) -> Vec<u8> {
    let mut w = std::io::Cursor::new(vec![]);
    let mut r = std::io::Cursor::new(source);
    let mut minify = super::html5minify::Minifier::new(&mut w);
    minify.omit_doctype(true);
    if let Ok(()) = minify.minify(&mut r) {
        w.into_inner()
    } else {
        source.bytes().collect()
    }
}

fn attr_value(attrs: &RefCell<Vec<html5ever::Attribute>>, name: LocalName) -> Option<String> {
    attrs.borrow().iter().find_map(|attr| {
        if attr.name.local == name {
            Some(attr.value.to_string())
        } else {
            None
        }
    })
}

/// The `align` attribute of a block element (`<p align="center">`), which
/// browsers still map to `text-align`.
fn block_align(attrs: &RefCell<Vec<html5ever::Attribute>>) -> Option<TextAlign> {
    let value = attr_value(attrs, local_name!("align"))?;
    match value.trim().to_ascii_lowercase().as_str() {
        "left" => Some(TextAlign::Left),
        "center" => Some(TextAlign::Center),
        "right" => Some(TextAlign::Right),
        _ => None,
    }
}

/// Wraps `node` in a root that lines its text up by `align`, if any.
fn aligned(node: BlockNode, align: Option<TextAlign>) -> BlockNode {
    match align {
        Some(align) => BlockNode::Root {
            children: vec![node],
            align: Some(align),
            indent: false,
            span: None,
        },
        None => node,
    }
}

/// Default `<mark>` background when the tag has no usable color.
pub(super) fn default_mark_color() -> Hsla {
    gpui::rgb(0xfef08a).into()
}

/// Get the highlight background color for a `<mark>` element.
///
/// Reads the `color` attribute first, then the `background-color` declaration
/// from the `style` attribute. Base accepts CSS hex plus common named colors.
fn mark_color(attrs: &RefCell<Vec<html5ever::Attribute>>) -> Option<Hsla> {
    mark_color_from_values(
        attr_value(attrs, local_name!("color")).as_deref(),
        attr_value(attrs, local_name!("style")).as_deref(),
    )
}

/// Resolve a `<mark>` color from raw `color` / `style` attribute values.
///
/// Same rules as the block HTML path: `color` wins, then
/// `style="background-color: …"`.
pub(super) fn mark_color_from_values(color: Option<&str>, style: Option<&str>) -> Option<Hsla> {
    if let Some(value) = color
        && let Some(color) = parse_mark_color(value.trim())
    {
        return Some(color);
    }

    style.and_then(|css_text| parse_mark_color(style_attrs(css_text).get("background-color")?))
}

fn parse_mark_color(value: &str) -> Option<Hsla> {
    if value.starts_with('#') {
        return gpui::Rgba::try_from(value).ok().map(Into::into);
    }
    match value.to_ascii_lowercase().as_str() {
        "black" => Some(gpui::rgb(0x000000).into()),
        "white" => Some(gpui::rgb(0xffffff).into()),
        "blue" => Some(gpui::rgb(0x3b82f6).into()),
        "yellow" => Some(gpui::rgb(0xfacc15).into()),
        _ => None,
    }
}

/// Get style properties to HashMap
/// TODO: Use cssparser to parse style attribute.
fn style_attrs(css_text: &str) -> HashMap<String, String> {
    let mut styles = HashMap::new();
    for decl in css_text.split(';') {
        let mut parts = decl.splitn(2, ':');
        if let (Some(key), Some(value)) = (parts.next(), parts.next()) {
            styles.insert(key.trim().to_lowercase(), value.trim().to_string());
        }
    }

    styles
}

/// Parse length value from style attribute.
///
/// When is percentage, it will be converted to relative length.
/// Else, it will be converted to pixels.
fn value_to_length(value: &str) -> Option<DefiniteLength> {
    if value.ends_with("%") {
        value
            .trim_end_matches("%")
            .parse::<f32>()
            .ok()
            .map(|v| relative(v / 100.))
    } else {
        value
            .trim_end_matches("px")
            .parse()
            .ok()
            .map(|v| px(v).into())
    }
}

/// Get width, height from attributes or parse them from style attribute.
fn attr_vertical_align(attrs: &RefCell<Vec<html5ever::Attribute>>) -> VerticalAlign {
    attr_value(attrs, local_name!("align"))
        .and_then(|align| VerticalAlign::from_html_align(&align))
        .unwrap_or_default()
}

fn attr_width_height(
    attrs: &RefCell<Vec<html5ever::Attribute>>,
) -> (Option<DefiniteLength>, Option<DefiniteLength>) {
    let mut width = None;
    let mut height = None;

    if let Some(value) = attr_value(attrs, local_name!("width")) {
        width = value_to_length(&value);
    }

    if let Some(value) = attr_value(attrs, local_name!("height")) {
        height = value_to_length(&value);
    }

    if width.is_none() || height.is_none() {
        let styles = attr_value(attrs, local_name!("style"))
            .map(|css_text| style_attrs(&css_text))
            .unwrap_or_default();
        if width.is_none() {
            width = styles.get("width").and_then(|v| value_to_length(&v));
        }
        if height.is_none() {
            height = styles.get("height").and_then(|v| value_to_length(&v));
        }
    }

    (width, height)
}

fn parse_table_row(table: &mut Table, node: &Rc<Node>) {
    let mut row = TableRow::default();
    let mut count = 0;
    for child in node.children.borrow().iter() {
        match child.data {
            NodeData::Element {
                ref name,
                ref attrs,
                ..
            } if name.local == local_name!("td") || name.local == local_name!("th") => {
                if child.children.borrow().is_empty() {
                    continue;
                }

                count += 1;
                parse_table_cell(&mut row, child, attrs);
            }
            _ => {}
        }
    }

    if count > 0 {
        table.children.push(row);
    }
}

fn parse_table_cell(
    row: &mut node::TableRow,
    node: &Rc<Node>,
    attrs: &RefCell<Vec<html5ever::Attribute>>,
) {
    let mut paragraph = HtmlParagraph::default();
    for child in node.children.borrow().iter() {
        parse_paragraph(&mut paragraph, child);
    }
    let width = attr_width_height(attrs).0;
    let table_cell = node::TableCell {
        children: paragraph.take(),
        width,
    };
    row.children.push(table_cell);
}

/// Trim text but leave at least one space.
///
/// - Before: " \r\n Hello world \t "
/// - After: " Hello world "
#[allow(dead_code)]
fn trim_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());

    for (i, c) in text.chars().enumerate() {
        if c.is_whitespace() {
            if i > 0 && out.ends_with(' ') {
                continue;
            }
        }
        out.push(c);
    }

    out
}

fn parse_paragraph(paragraph: &mut HtmlParagraph, node: &Rc<Node>) {
    fn push_merged(
        paragraph: &mut HtmlParagraph,
        text: String,
        marks: Vec<(Range<usize>, TextMark)>,
        new_mark: Option<TextMark>,
    ) {
        if text.is_empty() {
            return;
        }
        let mut node = InlineNode::new(text).marks(marks);
        if let Some(new_mark) = new_mark {
            let len = node.text.len();
            if let Some(last) = node.marks.last_mut()
                && last.0.start == 0
                && last.0.end == len
            {
                last.1.merge(new_mark);
            } else {
                node.marks.push((0..node.text.len(), new_mark));
            }
        }
        paragraph.push(node);
    }

    fn merge_children_with_mark(
        node: &Node,
        paragraph: &mut HtmlParagraph,
        new_mark: Option<TextMark>,
    ) {
        let mut merged_text = String::new();
        let mut merged_marks = Vec::new();
        let mut ends_with_break = None;

        for child in node.children.borrow().iter() {
            let mut child_paragraph = HtmlParagraph::default();
            parse_paragraph(&mut child_paragraph, &child);

            if !child_paragraph.content.is_empty() {
                ends_with_break = Some(child_paragraph.ends_with_break);
            }
            for node in child_paragraph.content.children {
                let offset = merged_text.len();
                merged_text.push_str(&node.text);
                for (range, child_mark) in node.marks {
                    merged_marks.push((range.start + offset..range.end + offset, child_mark));
                }

                if let Some(mut image) = node.image {
                    if let Some(link_mark) = new_mark.as_ref().and_then(|mark| mark.link.clone()) {
                        image.link = Some(link_mark);
                    }

                    push_merged(
                        paragraph,
                        std::mem::take(&mut merged_text),
                        std::mem::take(&mut merged_marks),
                        new_mark.clone(),
                    );

                    paragraph.push(InlineNode::image(image));
                }
            }
        }

        push_merged(paragraph, merged_text, merged_marks, new_mark);
        if let Some(ends_with_break) = ends_with_break {
            paragraph.ends_with_break = ends_with_break;
        }
    }

    match &node.data {
        NodeData::Text { contents } => {
            let part = &contents.borrow();
            paragraph.push_str(&part);
        }
        NodeData::Element { name, attrs, .. } => match name.local {
            local_name!("em") | local_name!("i") => {
                merge_children_with_mark(node, paragraph, Some(TextMark::default().italic()));
            }
            local_name!("strong") | local_name!("b") => {
                merge_children_with_mark(node, paragraph, Some(TextMark::default().bold()));
            }
            local_name!("del") | local_name!("s") => {
                merge_children_with_mark(
                    node,
                    paragraph,
                    Some(TextMark::default().strikethrough()),
                );
            }
            local_name!("u") => {
                merge_children_with_mark(node, paragraph, Some(TextMark::default().underline()));
            }
            local_name!("sup") => {
                merge_children_with_mark(node, paragraph, Some(TextMark::default().superscript()));
            }
            local_name!("sub") => {
                merge_children_with_mark(node, paragraph, Some(TextMark::default().subscript()));
            }
            local_name!("code") => {
                merge_children_with_mark(node, paragraph, Some(TextMark::default().code()));
            }
            local_name!("mark") => {
                let color = mark_color(&attrs).unwrap_or_else(default_mark_color);
                merge_children_with_mark(
                    node,
                    paragraph,
                    Some(TextMark::default().highlight(color)),
                );
            }
            local_name!("a") => {
                let link_mark = LinkMark {
                    url: attr_value(&attrs, local_name!("href"))
                        .unwrap_or_default()
                        .into(),
                    title: attr_value(&attrs, local_name!("title")).map(Into::into),
                    ..Default::default()
                };

                merge_children_with_mark(
                    node,
                    paragraph,
                    Some(TextMark::default().link(link_mark)),
                );
            }
            local_name!("q") => {
                let depth = quote_depth(node);
                let (open, close) = quote_marks(depth);
                paragraph.push_str(open);
                merge_children_with_mark(node, paragraph, None);
                paragraph.push_str(close);
            }
            local_name!("br") => {
                paragraph.push_break();
            }
            local_name!("img") => {
                let Some(src) = attr_value(attrs, local_name!("src")) else {
                    if cfg!(debug_assertions) {
                        tracing::warn!("Image node missing src attribute");
                    }
                    return;
                };

                let alt = attr_value(attrs, local_name!("alt"));
                let title = attr_value(attrs, local_name!("title"));
                let (width, height) = attr_width_height(attrs);
                let vertical_align = attr_vertical_align(attrs);

                paragraph.push_image(ImageNode {
                    url: src.into(),
                    alt: alt.map(Into::into),
                    width,
                    height,
                    vertical_align,
                    title: title.map(Into::into),
                    ..Default::default()
                });
            }
            _ => {
                merge_children_with_mark(node, paragraph, None);
            }
        },
        _ => {
            merge_children_with_mark(node, paragraph, None);
        }
    }
}

/// The quotation marks of a `<q>` nested in `depth` others: double outside,
/// single inside, alternating as the English quote pairs of CSS `quotes`.
pub(super) fn quote_marks(depth: usize) -> (&'static str, &'static str) {
    if depth % 2 == 0 {
        ("\u{201C}", "\u{201D}")
    } else {
        ("\u{2018}", "\u{2019}")
    }
}

/// How many `<q>` elements enclose `node`.
fn quote_depth(node: &Node) -> usize {
    let mut depth = 0;
    let mut parent = node.parent.take();
    node.parent.set(parent.clone());
    while let Some(weak) = parent {
        let Some(current) = weak.upgrade() else { break };
        if let NodeData::Element { name, .. } = &current.data
            && name.local == local_name!("q")
        {
            depth += 1;
        }
        parent = current.parent.take();
        current.parent.set(parent.clone());
    }
    depth
}

fn parse_node(
    node: &Rc<Node>,
    paragraph: &mut HtmlParagraph,
    cx: &mut NodeContext,
) -> Option<BlockNode> {
    match node.data {
        NodeData::Text { ref contents } => {
            let text = contents.borrow().to_string();
            if text.len() > 0 {
                paragraph.push_str(&text);
            }

            None
        }
        NodeData::Element {
            ref name,
            ref attrs,
            ..
        } => match name.local {
            // A line break inside the paragraph being built, as a markdown
            // hard break becomes. As a block of its own it landed apart from
            // the text on both sides, which then stayed on one line.
            local_name!("br") => {
                paragraph.push_break();
                None
            }
            local_name!("h1")
            | local_name!("h2")
            | local_name!("h3")
            | local_name!("h4")
            | local_name!("h5")
            | local_name!("h6") => {
                let mut children = vec![];
                consume_paragraph(&mut children, paragraph);

                let level = name
                    .local
                    .chars()
                    .last()
                    .unwrap_or('6')
                    .to_digit(10)
                    .unwrap_or(6) as u8;

                let mut paragraph = HtmlParagraph::default();
                for child in node.children.borrow().iter() {
                    parse_paragraph(&mut paragraph, child);
                }

                let heading = aligned(
                    BlockNode::Heading {
                        level,
                        children: paragraph.take(),
                        span: None,
                    },
                    block_align(attrs),
                );
                if children.len() > 0 {
                    children.push(heading);

                    Some(BlockNode::Root {
                        children,
                        align: None,
                        indent: false,
                        span: None,
                    })
                } else {
                    Some(heading)
                }
            }
            local_name!("img") => {
                // A browser draws nothing for an image without a source, so
                // leave the paragraph around it as it is.
                let Some(src) = attr_value(attrs, local_name!("src")) else {
                    if cfg!(debug_assertions) {
                        tracing::warn!("image node missing src attribute");
                    }
                    return None;
                };

                let mut children = vec![];
                consume_paragraph(&mut children, paragraph);

                let alt = attr_value(&attrs, local_name!("alt"));
                let title = attr_value(&attrs, local_name!("title"));
                let (width, height) = attr_width_height(&attrs);
                let vertical_align = attr_vertical_align(&attrs);

                let mut paragraph = HtmlParagraph::default();
                paragraph.push_image(ImageNode {
                    url: src.into(),
                    title: title.map(Into::into),
                    alt: alt.map(Into::into),
                    width,
                    height,
                    vertical_align,
                    ..Default::default()
                });

                if children.len() > 0 {
                    children.push(BlockNode::Paragraph(paragraph.take()));
                    Some(BlockNode::Root {
                        children,
                        align: None,
                        indent: false,
                        span: None,
                    })
                } else {
                    Some(BlockNode::Paragraph(paragraph.take()))
                }
            }
            local_name!("ul") | local_name!("ol") => {
                let ordered = name.local == local_name!("ol");
                let children = consume_children_nodes(node, paragraph, cx);
                Some(BlockNode::List {
                    children,
                    ordered,
                    start: None,
                    span: None,
                })
            }
            local_name!("li") => {
                let mut children = vec![];
                consume_paragraph(&mut children, paragraph);

                let mut ends_with_break = false;
                for child in node.children.borrow().iter() {
                    let mut child_paragraph = HtmlParagraph::default();
                    if let Some(child_node) = parse_node(child, &mut child_paragraph, cx) {
                        children.push(child_node);
                        ends_with_break = false;
                    }
                    if child_paragraph.content.text_len() > 0 {
                        ends_with_break = child_paragraph.ends_with_break;
                        // If last child is paragraph, merge child
                        if let Some(last_child) = children.last_mut() {
                            if let BlockNode::Paragraph(last_paragraph) = last_child {
                                last_paragraph.merge(child_paragraph.content);
                                continue;
                            }
                        }

                        children.push(BlockNode::Paragraph(child_paragraph.content));
                    }
                }

                if ends_with_break && let Some(BlockNode::Paragraph(last)) = children.last_mut() {
                    trim_trailing_break(last);
                }
                consume_paragraph(&mut children, paragraph);

                Some(BlockNode::ListItem {
                    children,
                    spread: false,
                    checked: None,
                    task_marker: None,
                    span: None,
                })
            }
            local_name!("table") => {
                let mut children = vec![];
                consume_paragraph(&mut children, paragraph);

                let mut table = Table::default();
                for child in node.children.borrow().iter() {
                    match child.data {
                        NodeData::Element { ref name, .. }
                            if name.local == local_name!("tbody")
                                || name.local == local_name!("thead") =>
                        {
                            for sub_child in child.children.borrow().iter() {
                                parse_table_row(&mut table, &sub_child);
                            }
                        }
                        _ => {
                            parse_table_row(&mut table, &child);
                        }
                    }
                }
                consume_paragraph(&mut children, paragraph);

                let table = BlockNode::Table(table);
                if children.len() > 0 {
                    children.push(table);
                    Some(BlockNode::Root {
                        children,
                        align: None,
                        indent: false,
                        span: None,
                    })
                } else {
                    Some(table)
                }
            }
            local_name!("blockquote") => {
                let children = consume_children_nodes(node, paragraph, cx);
                Some(BlockNode::Blockquote {
                    children,
                    span: None,
                })
            }
            local_name!("pre") => {
                let mut code = HtmlParagraph::default();
                for child in node.children.borrow().iter() {
                    parse_paragraph(&mut code, child);
                }
                let code = code.content.take().text();
                // A browser does not draw a line after the last line feed or
                // `<br>`; a fenced code block's code has no final line feed.
                let code = code.strip_suffix('\n').unwrap_or(&code);
                if code.is_empty() {
                    return None;
                }

                let mut children = vec![];
                consume_paragraph(&mut children, paragraph);
                let code_block = BlockNode::CodeBlock(CodeBlock::new(
                    code.to_string().into(),
                    pre_lang(node, attrs).map(Into::into),
                    None::<Span>,
                ));
                if children.is_empty() {
                    Some(code_block)
                } else {
                    children.push(code_block);
                    Some(BlockNode::Root {
                        children,
                        align: None,
                        indent: false,
                        span: None,
                    })
                }
            }
            local_name!("style") | local_name!("script") => None,
            _ => {
                if BLOCK_ELEMENTS.contains(&name.local.trim()) {
                    let mut children: Vec<BlockNode> = vec![];

                    // Case:
                    //
                    // Hello <p>Inner text of block element</p> World

                    // Insert before text as a node -- The "Hello"
                    consume_paragraph(&mut children, paragraph);

                    // Inner of the block element -- The "Inner text of block element"
                    let mut inner: Vec<BlockNode> = vec![];
                    for child in node.children.borrow().iter() {
                        if let Some(child_node) = parse_node(child, paragraph, cx) {
                            inner.push(child_node);
                        }
                    }
                    consume_paragraph(&mut inner, paragraph);

                    let align = block_align(attrs);
                    let indent = name.local == local_name!("dd");
                    if !inner.is_empty() && (align.is_some() || indent) {
                        children.push(BlockNode::Root {
                            children: inner,
                            align,
                            indent,
                            span: None,
                        });
                    } else {
                        children.extend(inner);
                    }

                    if children.is_empty() {
                        None
                    } else {
                        Some(BlockNode::Root {
                            children,
                            align: None,
                            indent: false,
                            span: None,
                        })
                    }
                } else {
                    // Others to as Inline
                    parse_paragraph(paragraph, node);

                    if paragraph.content.is_image() {
                        Some(BlockNode::Paragraph(paragraph.take()))
                    } else {
                        None
                    }
                }
            }
        },
        NodeData::Document => {
            let children = consume_children_nodes(node, paragraph, cx);
            Some(BlockNode::Root {
                children,
                align: None,
                indent: false,
                span: None,
            })
        }
        NodeData::Doctype { .. }
        | NodeData::Comment { .. }
        | NodeData::ProcessingInstruction { .. } => None,
    }
}

/// The language named by a `language-x` or `lang-x` class, on the `<code>`
/// inside a `<pre>` or else on the `<pre>`.
fn pre_lang(pre: &Node, pre_attrs: &RefCell<Vec<html5ever::Attribute>>) -> Option<String> {
    fn class_lang(attrs: &RefCell<Vec<html5ever::Attribute>>) -> Option<String> {
        attr_value(attrs, local_name!("class"))?
            .split_whitespace()
            .find_map(|class| {
                class
                    .strip_prefix("language-")
                    .or_else(|| class.strip_prefix("lang-"))
                    .filter(|lang| !lang.is_empty())
                    .map(str::to_string)
            })
    }

    pre.children
        .borrow()
        .iter()
        .find_map(|child| match &child.data {
            NodeData::Element { name, attrs, .. } if name.local == local_name!("code") => {
                class_lang(attrs)
            }
            _ => None,
        })
        .or_else(|| class_lang(pre_attrs))
}

fn consume_children_nodes(
    node: &Node,
    paragraph: &mut HtmlParagraph,
    cx: &mut NodeContext,
) -> Vec<BlockNode> {
    let mut children = vec![];
    consume_paragraph(&mut children, paragraph);
    for child in node.children.borrow().iter() {
        if let Some(child_node) = parse_node(child, paragraph, cx) {
            children.push(child_node);
        }
        consume_paragraph(&mut children, paragraph);
    }

    children
}

fn consume_paragraph(children: &mut Vec<BlockNode>, paragraph: &mut HtmlParagraph) {
    if paragraph.content.is_empty() {
        return;
    }

    children.push(BlockNode::Paragraph(paragraph.take()));
}

/// Drops one trailing HTML break after the parser has established its
/// provenance. The break may be a separate node or part of a marked run.
/// A standalone break is retained for Markdown's inline-HTML parser.
fn trim_trailing_break(paragraph: &mut Paragraph) {
    if let [only] = paragraph.children.as_slice()
        && only.text == "\n"
    {
        return;
    }
    let Some(last) = paragraph.children.last_mut() else {
        return;
    };
    let Some(text) = last.text.strip_suffix('\n').map(str::to_string) else {
        return;
    };
    if text.is_empty() {
        paragraph.children.pop();
        return;
    }
    let len = text.len();
    last.text = text.into();
    last.marks.retain_mut(|(range, _)| {
        range.end = range.end.min(len);
        range.start < range.end
    });
}
